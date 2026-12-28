use std::collections::HashMap;

use axum::{
    extract::{Request, State},
    Json,
};
use serde_json::{json, Map, Value};

use super::credentials::{compat_client_settings, ensure_sub_id};
use crate::{
    api::compat::{fail, ok, ok_msg, read_params},
    db::{self, models::Client},
    error::AppResult,
    service,
    state::AppState,
};

pub(in crate::api::compat) fn portable_client_record(client: &Client) -> Value {
    let creds = client.settings.0.as_object();
    let mut record = Map::new();
    record.insert(
        "id".into(),
        creds
            .and_then(|value| value.get("id"))
            .cloned()
            .unwrap_or_else(|| json!("")),
    );
    record.insert("email".into(), json!(client.email));
    record.insert("enable".into(), json!(client.enable));
    record.insert("totalGB".into(), json!(client.total));
    record.insert("expiryTime".into(), json!(client.expiry_time));
    record.insert("limitIp".into(), json!(client.limit_ip));
    record.insert("limitHwid".into(), json!(client.limit_hwid));
    record.insert(
        "subId".into(),
        creds
            .and_then(|value| value.get("subId"))
            .cloned()
            .unwrap_or_else(|| json!("")),
    );
    record.insert("comment".into(), json!(client.comment));
    record.insert("group".into(), json!(client.group_name));
    record.insert("reset".into(), json!(client.reset_days));
    record.insert("lastResetTime".into(), json!(client.last_reset_time));
    record.insert("createdAt".into(), json!(client.created_at * 1000));
    record.insert("updatedAt".into(), json!(client.updated_at * 1000));
    if let Some(creds) = creds {
        for (key, value) in creds {
            record.entry(key.clone()).or_insert(value.clone());
        }
    }
    Value::Object(record)
}

pub async fn clients_export(State(state): State<AppState>) -> AppResult<Json<Value>> {
    let clients = db::clients::list_all(&state.db).await?;
    let associations = db::client_inbounds::all(&state.db).await?;
    let items = clients
        .iter()
        .map(|client| {
            let inbound_ids = associations.get(&client.id).cloned().unwrap_or_default();
            json!({
                "client": portable_client_record(client),
                "inboundIds": inbound_ids,
                "traffic": {
                    "up": client.up,
                    "down": client.down,
                    "lastOnline": client.last_online * 1000,
                },
            })
        })
        .collect::<Vec<_>>();
    Ok(ok(Value::Array(items)))
}

pub(in crate::api::compat) fn portable_inbound_ids(value: Option<&Value>) -> Vec<i64> {
    let mut ids: Vec<i64> = value
        .and_then(Value::as_array)
        .map(|items| {
            items
                .iter()
                .filter_map(|item| {
                    item.as_i64()
                        .or_else(|| item.as_str().and_then(|text| text.trim().parse().ok()))
                })
                .collect()
        })
        .unwrap_or_default();
    ids.sort_unstable();
    ids.dedup();
    ids
}

pub(in crate::api::compat) fn portable_settings(client: &Map<String, Value>) -> Value {
    const CANONICAL_KEYS: [&str; 14] = [
        "email",
        "enable",
        "totalGB",
        "expiryTime",
        "limitIp",
        "limitHwid",
        "comment",
        "group",
        "reset",
        "lastResetTime",
        "createdAt",
        "updatedAt",
        "uuid",
        "traffic",
    ];
    let mut settings = Map::new();
    for (key, value) in client {
        if CANONICAL_KEYS.contains(&key.as_str()) {
            continue;
        }
        settings.insert(key.clone(), value.clone());
    }
    // 3x-ui exports the credential as "id"; a numeric "id" is a database row
    // and must not become a VLESS/Vmess credential.
    if !matches!(settings.get("id"), Some(Value::String(text)) if !text.is_empty()) {
        settings.remove("id");
        if let Some(uuid) = client
            .get("uuid")
            .and_then(Value::as_str)
            .filter(|value| !value.is_empty())
        {
            settings.insert("id".into(), json!(uuid));
        }
    }
    Value::Object(settings)
}

async fn create_portable_client(
    state: &AppState,
    client: &Map<String, Value>,
    email: &str,
    inbound_ids: &[i64],
) -> Result<Client, String> {
    if db::clients::email_exists(&state.db, email, None)
        .await
        .map_err(|err| err.to_string())?
    {
        return Err("邮箱已存在".into());
    }
    let mut params: HashMap<String, String> = client
        .iter()
        .map(|(key, value)| {
            let text = match value {
                Value::String(text) => text.clone(),
                other => other.to_string(),
            };
            (key.clone(), text)
        })
        .collect();
    if let Some(credential) = client
        .get("uuid")
        .and_then(Value::as_str)
        .or_else(|| client.get("id").and_then(Value::as_str))
        .filter(|value| !value.is_empty())
    {
        params.insert("uuid".into(), credential.to_string());
    }
    params.insert(
        "inboundIds".into(),
        serde_json::to_string(inbound_ids).unwrap_or_default(),
    );
    let defaults = compat_client_settings(&state.db, &params, email, None, inbound_ids).await?;
    let mut settings = portable_settings(client);
    if let (Some(settings), Some(defaults)) = (settings.as_object_mut(), defaults.as_object()) {
        for (key, value) in defaults {
            settings.insert(key.clone(), value.clone());
        }
    }
    ensure_sub_id(&mut settings);
    let input = db::clients::ClientInput {
        inbound_id: inbound_ids[0],
        email: email.to_string(),
        enable: client
            .get("enable")
            .and_then(Value::as_bool)
            .unwrap_or(true),
        total: client.get("totalGB").and_then(Value::as_i64).unwrap_or(0),
        expiry_time: client
            .get("expiryTime")
            .and_then(Value::as_i64)
            .unwrap_or(0),
        settings,
        comment: client
            .get("comment")
            .and_then(Value::as_str)
            .unwrap_or_default()
            .to_string(),
        group_name: client
            .get("group")
            .and_then(Value::as_str)
            .unwrap_or_default()
            .to_string(),
        limit_ip: client.get("limitIp").and_then(Value::as_i64).unwrap_or(0),
        limit_hwid: client.get("limitHwid").and_then(Value::as_i64).unwrap_or(0),
        reset_days: client.get("reset").and_then(Value::as_i64).unwrap_or(0),
    };
    let id = db::clients::create(&state.db, &input)
        .await
        .map_err(|err| err.to_string())?;
    db::client_inbounds::set_for_client(&state.db, id, inbound_ids)
        .await
        .map_err(|err| err.to_string())?;
    db::clients::get(&state.db, id)
        .await
        .map_err(|err| err.to_string())?
        .ok_or_else(|| "客户端不存在".to_string())
}

pub async fn clients_import(State(state): State<AppState>, req: Request) -> AppResult<Json<Value>> {
    let params = read_params(req).await?;
    let Some(raw) = params.get("data") else {
        return Ok(fail("缺少 data 参数"));
    };
    let items: Vec<Value> = match serde_json::from_str(raw) {
        Ok(Value::Array(items)) => items,
        Ok(_) => return Ok(fail("客户端数据必须为 JSON 数组")),
        Err(err) => return Ok(fail(format!("客户端 JSON 无效：{err}"))),
    };
    let mut created = 0usize;
    let mut skipped = Vec::new();
    for item in items {
        let Some(object) = item.as_object() else {
            skipped.push(json!({ "email": "", "reason": "item must be a JSON object" }));
            continue;
        };
        let Some(client) = object.get("client").and_then(Value::as_object) else {
            skipped.push(json!({ "email": "", "reason": "item is missing client" }));
            continue;
        };
        let email = client
            .get("email")
            .and_then(Value::as_str)
            .map(str::trim)
            .unwrap_or_default()
            .to_string();
        if email.is_empty() {
            skipped.push(json!({ "email": "", "reason": "client email is required" }));
            continue;
        }
        let inbound_ids = portable_inbound_ids(object.get("inboundIds"));
        if inbound_ids.is_empty() {
            skipped.push(json!({
                "email": email,
                "reason": "至少需要关联一个入站",
            }));
            continue;
        }
        match create_portable_client(&state, client, &email, &inbound_ids).await {
            Ok(client) => {
                created += 1;
                if let Some(traffic) = object.get("traffic") {
                    let up = traffic
                        .get("up")
                        .and_then(Value::as_i64)
                        .unwrap_or(0)
                        .max(0);
                    let down = traffic
                        .get("down")
                        .and_then(Value::as_i64)
                        .unwrap_or(0)
                        .max(0);
                    let last_online = traffic
                        .get("lastOnline")
                        .and_then(Value::as_i64)
                        .unwrap_or(0)
                        .max(0)
                        / 1000;
                    if up != 0 || down != 0 || last_online != 0 {
                        db::clients::set_traffic(&state.db, client.id, up, down, last_online)
                            .await?;
                    }
                }
            }
            Err(reason) => skipped.push(json!({ "email": email, "reason": reason })),
        }
    }
    if created > 0 {
        if let Err(err) = service::apply(&state).await {
            return Ok(fail(format!("客户端已导入，但应用 Xray 配置失败：{err}")));
        }
    }
    let msg = if skipped.is_empty() {
        format!("已导入 {created} 个客户端")
    } else {
        format!("已导入 {created} 个客户端，跳过 {} 个", skipped.len())
    };
    Ok(ok_msg(
        msg,
        json!({ "created": created, "skipped": skipped }),
    ))
}
