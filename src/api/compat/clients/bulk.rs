use std::collections::HashMap;

use axum::{
    body::to_bytes,
    extract::{Path, Request, State},
    Json,
};
use serde_json::{json, Map, Value};

use super::create_client_from_params;
use super::credentials::compat_client_settings;
use crate::{
    api::compat::{fail, json_i64_list, json_string_list, ok_msg, read_params},
    db,
    error::AppResult,
    service,
    state::AppState,
};

#[derive(serde::Deserialize)]
struct BulkClientItem {
    client: Map<String, Value>,
    #[serde(default, rename = "inboundIds")]
    inbound_ids: Vec<i64>,
}

pub async fn clients_bulk_create(
    State(state): State<AppState>,
    req: Request,
) -> AppResult<Json<Value>> {
    let bytes = to_bytes(req.into_body(), 2 << 20)
        .await
        .map_err(|err| crate::error::AppError::BadRequest(format!("读取请求内容失败：{err}")))?;
    let items: Vec<BulkClientItem> = serde_json::from_slice(&bytes)
        .map_err(|err| crate::error::AppError::BadRequest(format!("JSON 格式无效：{err}")))?;
    let mut created = 0usize;
    let mut skipped = Vec::new();
    for item in items {
        let mut params: HashMap<String, String> = item
            .client
            .iter()
            .map(|(key, value)| {
                let text = match value {
                    Value::String(text) => text.clone(),
                    other => other.to_string(),
                };
                (key.clone(), text)
            })
            .collect();
        if !item.inbound_ids.is_empty() {
            params.insert(
                "inboundIds".into(),
                serde_json::to_string(&item.inbound_ids).unwrap_or_default(),
            );
        }
        match create_client_from_params(&state, &params).await {
            Ok(_) => created += 1,
            Err(reason) => skipped.push(json!({
                "email": params.get("email").cloned().unwrap_or_default(),
                "reason": reason,
            })),
        }
    }
    if created > 0 {
        if let Err(err) = service::apply(&state).await {
            return Ok(fail(format!("客户端已保存，但应用 Xray 配置失败：{err}")));
        }
    }
    tracing::info!(created, skipped = skipped.len(), "clients bulk created");
    let msg = if skipped.is_empty() {
        format!("已批量创建 {created} 个客户端")
    } else {
        format!("已创建 {created} 个客户端，跳过 {} 个", skipped.len())
    };
    Ok(ok_msg(
        msg,
        json!({ "created": created, "skipped": skipped }),
    ))
}

async fn set_clients_enable(state: &AppState, emails: &[String], enable: bool) -> AppResult<Value> {
    let mut affected = 0;
    for email in emails {
        if let Some(client) = db::clients::find_by_email(&state.db, email).await? {
            db::clients::set_enable(&state.db, client.id, enable).await?;
            affected += 1;
        }
    }
    if affected > 0 {
        let _ = service::apply(state).await;
    }
    Ok(json!({ "affected": affected }))
}

pub async fn clients_bulk_enable(
    State(state): State<AppState>,
    req: Request,
) -> AppResult<Json<Value>> {
    let params = read_params(req).await?;
    let emails = json_string_list(&params, "emails");
    let obj = set_clients_enable(&state, &emails, true).await?;
    let affected = obj.get("affected").and_then(Value::as_i64).unwrap_or(0);
    Ok(ok_msg(format!("已启用 {affected} 个客户端"), obj))
}

pub async fn clients_bulk_disable(
    State(state): State<AppState>,
    req: Request,
) -> AppResult<Json<Value>> {
    let params = read_params(req).await?;
    let emails = json_string_list(&params, "emails");
    let obj = set_clients_enable(&state, &emails, false).await?;
    let affected = obj.get("affected").and_then(Value::as_i64).unwrap_or(0);
    Ok(ok_msg(format!("已禁用 {affected} 个客户端"), obj))
}

pub async fn clients_bulk_del(
    State(state): State<AppState>,
    req: Request,
) -> AppResult<Json<Value>> {
    let params = read_params(req).await?;
    let emails = json_string_list(&params, "emails");
    let mut affected = 0;
    for email in &emails {
        if let Some(client) = db::clients::find_by_email(&state.db, email).await? {
            db::clients::delete(&state.db, client.id).await?;
            affected += 1;
        }
    }
    db::client_inbounds::delete_orphans(&state.db).await?;
    if affected > 0 {
        let _ = service::apply(&state).await;
    }
    Ok(ok_msg(
        format!("已删除 {affected} 个客户端"),
        json!({ "affected": affected, "deleted": affected }),
    ))
}

pub async fn clients_bulk_adjust(
    State(state): State<AppState>,
    req: Request,
) -> AppResult<Json<Value>> {
    let params = read_params(req).await?;
    let emails = json_string_list(&params, "emails");
    let add_days = params
        .get("addDays")
        .and_then(|value| value.parse::<i64>().ok())
        .unwrap_or(0);
    let add_bytes = params
        .get("addBytes")
        .and_then(|value| value.parse::<i64>().ok())
        .unwrap_or(0);
    let mut affected = 0;
    for email in &emails {
        if let Some(client) = db::clients::find_by_email(&state.db, email).await? {
            db::clients::adjust(&state.db, client.id, add_days * 86_400_000, add_bytes).await?;
            affected += 1;
        }
    }
    if affected > 0 {
        let _ = service::apply(&state).await;
    }
    Ok(ok_msg(
        format!("已调整 {affected} 个客户端额度"),
        json!({ "affected": affected }),
    ))
}

async fn attach_emails(
    state: &AppState,
    emails: &[String],
    inbound_ids: &[i64],
    attach: bool,
) -> AppResult<Value> {
    let mut affected = 0;
    let empty_params = HashMap::new();
    for email in emails {
        let Some(client) = db::clients::find_by_email(&state.db, email).await? else {
            continue;
        };
        if attach && !inbound_ids.is_empty() {
            let next_settings = compat_client_settings(
                &state.db,
                &empty_params,
                &client.email,
                Some(&client),
                inbound_ids,
            )
            .await
            .map_err(crate::error::AppError::BadRequest)?;
            if next_settings != client.settings.0 {
                let input = db::clients::ClientInput {
                    inbound_id: client.inbound_id,
                    email: client.email.clone(),
                    enable: client.enable,
                    total: client.total,
                    expiry_time: client.expiry_time,
                    settings: next_settings,
                    comment: client.comment.clone(),
                    group_name: client.group_name.clone(),
                    limit_ip: client.limit_ip,
                    limit_hwid: client.limit_hwid,
                    reset_days: client.reset_days,
                };
                db::clients::update(&state.db, client.id, &input).await?;
            }
        }
        for inbound_id in inbound_ids {
            if attach {
                db::client_inbounds::attach(&state.db, client.id, *inbound_id).await?;
            } else {
                db::client_inbounds::detach(&state.db, client.id, *inbound_id).await?;
            }
        }
        affected += 1;
    }
    db::client_inbounds::delete_orphans(&state.db).await?;
    if affected > 0 {
        service::apply(state).await.map_err(|err| {
            crate::error::AppError::Apply(format!("关联已保存，但应用 Xray 配置失败：{err}"))
        })?;
    }
    Ok(json!({ "affected": affected }))
}

pub async fn clients_bulk_attach(
    State(state): State<AppState>,
    req: Request,
) -> AppResult<Json<Value>> {
    let params = read_params(req).await?;
    let emails = json_string_list(&params, "emails");
    let ids = json_i64_list(&params, "inboundIds");
    let obj = attach_emails(&state, &emails, &ids, true).await?;
    let affected = obj.get("affected").and_then(Value::as_i64).unwrap_or(0);
    Ok(ok_msg(format!("已为 {affected} 个客户端关联入站"), obj))
}

pub async fn clients_bulk_detach(
    State(state): State<AppState>,
    req: Request,
) -> AppResult<Json<Value>> {
    let params = read_params(req).await?;
    let emails = json_string_list(&params, "emails");
    let ids = json_i64_list(&params, "inboundIds");
    let obj = attach_emails(&state, &emails, &ids, false).await?;
    let affected = obj.get("affected").and_then(Value::as_i64).unwrap_or(0);
    Ok(ok_msg(format!("已为 {affected} 个客户端解绑入站"), obj))
}

pub async fn client_attach(
    State(state): State<AppState>,
    Path(email): Path<String>,
    req: Request,
) -> AppResult<Json<Value>> {
    let params = read_params(req).await?;
    let ids = json_i64_list(&params, "inboundIds");
    Ok(ok_msg(
        "已关联入站",
        attach_emails(&state, &[email], &ids, true).await?,
    ))
}

pub async fn client_detach(
    State(state): State<AppState>,
    Path(email): Path<String>,
    req: Request,
) -> AppResult<Json<Value>> {
    let params = read_params(req).await?;
    let ids = json_i64_list(&params, "inboundIds");
    Ok(ok_msg(
        "已解绑入站",
        attach_emails(&state, &[email], &ids, false).await?,
    ))
}

pub async fn clients_groups_bulk_add(
    State(state): State<AppState>,
    req: Request,
) -> AppResult<Json<Value>> {
    let params = read_params(req).await?;
    let emails = json_string_list(&params, "emails");
    let group = params.get("group").cloned().unwrap_or_default();
    let mut affected = 0;
    for email in &emails {
        if let Some(client) = db::clients::find_by_email(&state.db, email).await? {
            db::clients::set_group(&state.db, client.id, &group).await?;
            affected += 1;
        }
    }
    Ok(ok_msg(
        format!("已将 {affected} 个客户端加入分组「{group}」"),
        json!({ "affected": affected }),
    ))
}

pub async fn clients_groups_bulk_remove(
    State(state): State<AppState>,
    req: Request,
) -> AppResult<Json<Value>> {
    let params = read_params(req).await?;
    let emails = json_string_list(&params, "emails");
    let mut affected = 0;
    for email in &emails {
        if let Some(client) = db::clients::find_by_email(&state.db, email).await? {
            db::clients::set_group(&state.db, client.id, "").await?;
            affected += 1;
        }
    }
    Ok(ok_msg(
        format!("已将 {affected} 个客户端移出分组"),
        json!({ "affected": affected }),
    ))
}

pub async fn clients_del_depleted(State(state): State<AppState>) -> AppResult<Json<Value>> {
    let deleted = db::clients::delete_depleted(&state.db).await?;
    db::client_inbounds::delete_orphans(&state.db).await?;
    if deleted > 0 {
        let _ = service::apply(&state).await;
    }
    Ok(ok_msg(
        format!("已清理 {deleted} 个已耗尽客户端"),
        json!({ "deleted": deleted }),
    ))
}

pub async fn clients_del_orphans(State(state): State<AppState>) -> AppResult<Json<Value>> {
    db::client_inbounds::delete_orphans(&state.db).await?;
    let clients = db::clients::list_all(&state.db).await?;
    let mut deleted = 0;
    for client in clients {
        let ids = db::client_inbounds::ids_for_client(&state.db, client.id).await?;
        if ids.is_empty() {
            db::clients::delete(&state.db, client.id).await?;
            deleted += 1;
        }
    }
    Ok(ok_msg(
        format!("已清理 {deleted} 个孤立客户端"),
        json!({ "deleted": deleted }),
    ))
}
