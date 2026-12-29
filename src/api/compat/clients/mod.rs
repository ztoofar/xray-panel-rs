mod bulk;
mod credentials;
mod portable;

pub use bulk::{
    client_attach, client_detach, clients_bulk_adjust, clients_bulk_attach, clients_bulk_create,
    clients_bulk_del, clients_bulk_detach, clients_bulk_disable, clients_bulk_enable,
    clients_del_depleted, clients_del_orphans, clients_groups_bulk_add, clients_groups_bulk_remove,
};
pub(in crate::api::compat) use credentials::{
    compat_client_settings, ensure_sub_id, ensure_wireguard_credentials, random_alnum, random_b64,
};
pub use portable::{clients_export, clients_import};

use std::collections::{HashMap, HashSet};

use axum::{
    extract::{Path, Query, Request, State},
    http::HeaderMap,
    Json,
};
use serde_json::{json, Map, Value};

use super::{fail, ok, ok_msg, read_params, stored_settings};
use crate::{
    db::{
        self,
        models::{now, Client},
    },
    error::AppResult,
    service,
    state::{AppState, SpeedSample},
};
pub async fn client_sub_links(
    State(state): State<AppState>,
    Path(sub_id): Path<String>,
    headers: HeaderMap,
) -> AppResult<Json<Value>> {
    let address = crate::api::inbounds::public_address(&state, &headers).await?;
    let clients = db::clients::list_all(&state.db).await?;
    let associations = db::client_inbounds::all(&state.db).await?;
    let mut links = Vec::new();
    for client in &clients {
        let stored = client
            .settings
            .0
            .get("subId")
            .and_then(Value::as_str)
            .unwrap_or_default();
        if stored.is_empty() || stored != sub_id {
            continue;
        }
        let ids = associations
            .get(&client.id)
            .cloned()
            .unwrap_or_else(|| vec![client.inbound_id]);
        for id in ids {
            let Some(inbound) = db::inbounds::get(&state.db, id).await? else {
                continue;
            };
            if let Ok(Some(link)) = crate::xray::link::client_link(&inbound, client, &address) {
                links.push(Value::String(link));
            }
        }
    }
    Ok(ok(Value::Array(links)))
}

pub async fn clients_list(State(state): State<AppState>) -> AppResult<Json<Value>> {
    let mut clients = db::clients::list_all(&state.db).await?;
    let associations = db::client_inbounds::all(&state.db).await?;
    let current_month = crate::traffic::month_key(now());
    let monthly = db::client_traffic::current_month_map(&state.db, &current_month).await?;
    for client in &mut clients {
        client.inbound_ids = associations
            .get(&client.id)
            .cloned()
            .unwrap_or_else(|| vec![client.inbound_id]);
    }
    let speeds = state.traffic_speeds.lock().await;
    Ok(ok(Value::Array(
        clients
            .iter()
            .map(|client| {
                client_record(
                    client,
                    speeds.clients.get(&client.email).copied(),
                    monthly.get(&client.id).copied().unwrap_or((0, 0)),
                )
            })
            .collect(),
    )))
}

pub async fn clients_paged(
    State(state): State<AppState>,
    Query(query): Query<HashMap<String, String>>,
) -> AppResult<Json<Value>> {
    let mut clients = db::clients::list_all(&state.db).await?;
    let associations = db::client_inbounds::all(&state.db).await?;
    let current_month = crate::traffic::month_key(now());
    let monthly = db::client_traffic::current_month_map(&state.db, &current_month).await?;
    let inbound_protocols: HashMap<i64, String> = db::inbounds::list(&state.db)
        .await?
        .into_iter()
        .map(|inbound| (inbound.id, inbound.protocol))
        .collect();
    for client in &mut clients {
        client.inbound_ids = associations
            .get(&client.id)
            .cloned()
            .unwrap_or_else(|| vec![client.inbound_id]);
    }
    let page = query
        .get("page")
        .and_then(|value| value.parse::<usize>().ok())
        .unwrap_or(1)
        .max(1);
    let page_size = query
        .get("pageSize")
        .and_then(|value| value.parse::<usize>().ok())
        .unwrap_or(25)
        .clamp(1, 1000);
    let search = query
        .get("search")
        .map(|value| value.to_ascii_lowercase())
        .unwrap_or_default();
    let stored = stored_settings(&db::settings::get_all(&state.db).await?);
    let expire_diff_ms = stored
        .get("expireDiff")
        .and_then(Value::as_i64)
        .unwrap_or(0)
        .saturating_mul(86_400_000);
    let traffic_diff_bytes = stored
        .get("trafficDiff")
        .and_then(Value::as_i64)
        .unwrap_or(0)
        .saturating_mul(1_073_741_824);
    let now_ms = now() * 1000;

    let csv = |key: &str| -> HashSet<String> {
        query
            .get(key)
            .map(|raw| {
                raw.split(',')
                    .map(str::trim)
                    .filter(|value| !value.is_empty())
                    .map(str::to_string)
                    .collect()
            })
            .unwrap_or_default()
    };
    let buckets = csv("filter");
    let protocols = csv("protocol");
    let groups = csv("group");
    let inbound_ids: HashSet<i64> = csv("inbound")
        .iter()
        .filter_map(|value| value.parse().ok())
        .collect();
    let expiry_from = query
        .get("expiryFrom")
        .and_then(|value| value.parse::<i64>().ok())
        .unwrap_or(0);
    let expiry_to = query
        .get("expiryTo")
        .and_then(|value| value.parse::<i64>().ok())
        .unwrap_or(0);
    let usage_from = query
        .get("usageFrom")
        .and_then(|value| value.parse::<i64>().ok())
        .unwrap_or(0);
    let usage_to = query
        .get("usageTo")
        .and_then(|value| value.parse::<i64>().ok())
        .unwrap_or(0);
    let has_comment = query.get("hasComment").map(String::as_str);
    let has_tg_id = query.get("hasTgId").map(String::as_str);
    let auto_renew = query.get("autoRenew").map(String::as_str);

    let online_emails: HashSet<String> = state.lock_online().clients.keys().cloned().collect();
    let filtered: Vec<&Client> = clients
        .iter()
        .filter(|client| {
            if !search.is_empty() && !client_matches_search(client, &search) {
                return false;
            }
            if !buckets.is_empty() {
                let bucket = client_bucket(client, now_ms, expire_diff_ms, traffic_diff_bytes);
                let matches = buckets.contains(bucket)
                    || (buckets.contains("online") && online_emails.contains(&client.email));
                if !matches {
                    return false;
                }
            }
            if !groups.is_empty() && !groups.contains(&client.group_name) {
                return false;
            }
            if !protocols.is_empty()
                && !client.inbound_ids.iter().any(|id| {
                    inbound_protocols
                        .get(id)
                        .is_some_and(|protocol| protocols.contains(protocol))
                })
            {
                return false;
            }
            if !inbound_ids.is_empty()
                && !client.inbound_ids.iter().any(|id| inbound_ids.contains(id))
            {
                return false;
            }
            let expiry = expiry_ms(client.expiry_time);
            if expiry_from > 0 && (expiry <= 0 || expiry < expiry_from) {
                return false;
            }
            if expiry_to > 0 && (expiry <= 0 || expiry > expiry_to) {
                return false;
            }
            let (month_up, month_down) = monthly.get(&client.id).copied().unwrap_or((0, 0));
            let used = month_up.max(month_down);
            if usage_from > 0 && used < usage_from {
                return false;
            }
            if usage_to > 0 && used > usage_to {
                return false;
            }
            let commented = !client.comment.trim().is_empty();
            if has_comment == Some("yes") && !commented {
                return false;
            }
            if has_comment == Some("no") && commented {
                return false;
            }
            // The panel does not model Telegram ids or auto-renew yet.
            if has_tg_id == Some("yes") || auto_renew == Some("on") {
                return false;
            }
            true
        })
        .collect();

    let sort = query.get("sort").map(String::as_str).unwrap_or("createdAt");
    let descending = query
        .get("order")
        .is_some_and(|order| order == "descend" || order == "desc");
    let mut sorted = filtered;
    sorted.sort_by(|a, b| {
        let ordering = match sort {
            "email" => a
                .email
                .to_ascii_lowercase()
                .cmp(&b.email.to_ascii_lowercase()),
            "updatedAt" => a.updated_at.cmp(&b.updated_at),
            "lastOnline" => a.last_online.cmp(&b.last_online),
            "traffic" => {
                let (a_up, a_down) = monthly.get(&a.id).copied().unwrap_or((0, 0));
                let (b_up, b_down) = monthly.get(&b.id).copied().unwrap_or((0, 0));
                a_up.max(a_down).cmp(&b_up.max(b_down))
            }
            "remaining" => remaining_bytes(a).cmp(&remaining_bytes(b)),
            "expiryTime" => expiry_ms(a.expiry_time).cmp(&expiry_ms(b.expiry_time)),
            _ => a.created_at.cmp(&b.created_at),
        };
        if descending {
            ordering.reverse()
        } else {
            ordering
        }
    });

    let total = clients.len();
    let filtered_count = sorted.len();
    let start = (page - 1) * page_size;
    let speeds = state.traffic_speeds.lock().await;
    let items: Vec<Value> = sorted
        .iter()
        .skip(start)
        .take(page_size)
        .map(|client| {
            client_record(
                client,
                speeds.clients.get(&client.email).copied(),
                monthly.get(&client.id).copied().unwrap_or((0, 0)),
            )
        })
        .collect();

    let active = clients.iter().filter(|client| client.enable).count();
    let mut depleted_emails = Vec::new();
    let mut expiring_emails = Vec::new();
    let mut deactive_emails = Vec::new();
    for client in &clients {
        match client_bucket(client, now_ms, expire_diff_ms, traffic_diff_bytes) {
            "depleted" => depleted_emails.push(client.email.clone()),
            "expiring" => expiring_emails.push(client.email.clone()),
            "deactive" => deactive_emails.push(client.email.clone()),
            _ => {}
        }
    }
    let online: Vec<String> = online_emails.iter().cloned().collect();
    let mut groups: Vec<String> = clients
        .iter()
        .map(|client| client.group_name.clone())
        .filter(|name| !name.trim().is_empty())
        .collect();
    groups.sort();
    groups.dedup();

    Ok(ok(json!({
        "items": items,
        "total": total,
        "filtered": filtered_count,
        "page": page,
        "pageSize": page_size,
        "summary": {
            "total": total,
            "active": active,
            "onlineCount": online.len(),
            "depletedCount": depleted_emails.len(),
            "expiringCount": expiring_emails.len(),
            "deactiveCount": deactive_emails.len(),
            "online": online,
            "depleted": depleted_emails,
            "expiring": expiring_emails,
            "deactive": deactive_emails,
        },
        "groups": groups,
    })))
}

fn client_matches_search(client: &Client, needle: &str) -> bool {
    if client.email.to_ascii_lowercase().contains(needle)
        || client.comment.to_ascii_lowercase().contains(needle)
        || client.group_name.to_ascii_lowercase().contains(needle)
    {
        return true;
    }
    let Some(credentials) = client.settings.0.as_object() else {
        return false;
    };
    ["subId", "id", "password", "user", "pass"]
        .iter()
        .any(|key| {
            credentials
                .get(*key)
                .and_then(Value::as_str)
                .is_some_and(|value| value.to_ascii_lowercase().contains(needle))
        })
}

fn expiry_ms(value: i64) -> i64 {
    if value > 0 && value < 100_000_000_000 {
        value.saturating_mul(1000)
    } else {
        value
    }
}

fn remaining_bytes(client: &Client) -> i64 {
    if client.total <= 0 {
        i64::MAX
    } else {
        (client.total - client.up.max(client.down)).max(0)
    }
}

fn client_bucket(
    client: &Client,
    now_ms: i64,
    expire_diff_ms: i64,
    traffic_diff_bytes: i64,
) -> &'static str {
    let used = client.up.max(client.down);
    let expiry = expiry_ms(client.expiry_time);
    let expired = expiry > 0 && expiry <= now_ms;
    let exhausted = client.total > 0 && used >= client.total;
    if expired || exhausted {
        return "depleted";
    }
    if !client.enable {
        return "deactive";
    }
    let expiring = (expiry > 0 && expiry - now_ms < expire_diff_ms)
        || (client.total > 0 && client.total - used < traffic_diff_bytes);
    if expiring {
        "expiring"
    } else {
        "active"
    }
}

pub async fn clients_onlines(State(state): State<AppState>) -> Json<Value> {
    let emails: Vec<String> = state.lock_online().clients.keys().cloned().collect();
    ok(json!(emails))
}

pub async fn clients_onlines_by_guid(State(state): State<AppState>) -> Json<Value> {
    let emails: Vec<String> = state.lock_online().clients.keys().cloned().collect();
    // Local inbounds carry an empty originNodeGuid, so key the local bucket ''
    // (the frontend's node-key fallback).
    ok(json!({ "": emails }))
}

pub async fn clients_online_ips(State(state): State<AppState>) -> Json<Value> {
    let online = state.lock_online();
    let mut out = Map::new();
    for (email, user) in online.clients.iter() {
        if !user.ips.is_empty() {
            let ips: Vec<&str> = user.ips.iter().map(|entry| entry.ip.as_str()).collect();
            out.insert(email.clone(), json!(ips));
        }
    }
    ok(Value::Object(out))
}

pub async fn clients_online_inbounds(State(state): State<AppState>) -> Json<Value> {
    let online = state.lock_online();
    let mut out = Map::new();
    for (email, user) in online.clients.iter() {
        if !user.inbounds.is_empty() {
            out.insert(email.clone(), json!(user.inbounds));
        }
    }
    ok(Value::Object(out))
}

pub async fn clients_active_inbounds(State(state): State<AppState>) -> Json<Value> {
    let tags = state.lock_online().active_inbounds.clone();
    ok(json!({ "": tags }))
}

pub async fn clients_last_online(State(state): State<AppState>) -> AppResult<Json<Value>> {
    let clients = db::clients::list_all(&state.db).await?;
    let mut map = Map::new();
    for client in clients {
        if client.last_online > 0 {
            map.insert(client.email, json!(client.last_online * 1000));
        }
    }
    Ok(ok(Value::Object(map)))
}

/// One client's traffic by month for the details modal. The current month is
/// always present (zero-filled when no byte moved yet) so the UI can select it
/// as the default without a second request.
pub async fn clients_traffic_monthly(
    State(state): State<AppState>,
    req: Request,
) -> AppResult<Json<Value>> {
    let params = read_params(req).await?;
    let email = params.get("email").map(String::as_str).unwrap_or("").trim();
    if email.is_empty() {
        return Ok(fail("缺少客户端邮箱"));
    }
    let Some(client) = db::clients::find_by_email(&state.db, email).await? else {
        return Ok(fail("客户端不存在"));
    };
    let current_month = crate::traffic::month_key(now());
    let mut months = db::client_traffic::monthly_for_client(&state.db, client.id).await?;
    if !months.iter().any(|entry| entry.month == current_month) {
        months.insert(
            0,
            db::client_traffic::MonthlyTraffic {
                month: current_month.clone(),
                up: 0,
                down: 0,
            },
        );
    }
    let months: Vec<Value> = months
        .into_iter()
        .map(|entry| {
            json!({
                "month": entry.month,
                "up": entry.up,
                "down": entry.down,
            })
        })
        .collect();
    Ok(ok(json!({
        "currentMonth": current_month,
        "months": months,
    })))
}

pub async fn clients_groups(State(state): State<AppState>) -> AppResult<Json<Value>> {
    let clients = db::clients::list_all(&state.db).await?;
    let mut names: Vec<String> = clients
        .into_iter()
        .map(|client| client.group_name)
        .filter(|name| !name.trim().is_empty())
        .collect();
    names.sort();
    names.dedup();
    Ok(ok(Value::Array(
        names
            .into_iter()
            .map(|name| json!({ "name": name }))
            .collect(),
    )))
}

pub(super) fn client_record(
    client: &Client,
    speed: Option<SpeedSample>,
    monthly: (i64, i64),
) -> Value {
    let creds = client.settings.0.as_object();
    let mut record = Map::new();
    record.insert("id".into(), json!(client.id));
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
    let inbound_ids = if client.inbound_ids.is_empty() {
        vec![client.inbound_id]
    } else {
        client.inbound_ids.clone()
    };
    record.insert("inboundIds".into(), json!(inbound_ids));
    record.insert(
        "traffic".into(),
        json!({
            "up": client.up,
            "down": client.down,
            "monthlyUp": monthly.0,
            "monthlyDown": monthly.1,
            // Rates from the last traffic tick (bytes/s); 0 when idle. The
            // frontend no longer has to diff successive list snapshots, which
            // used to freeze the speed display on an all-idle panel.
            "upSpeed": speed.map(|value| value.up).unwrap_or(0),
            "downSpeed": speed.map(|value| value.down).unwrap_or(0),
            "total": client.total,
            "expiryTime": client.expiry_time,
            "enable": client.enable,
            // 3x-ui's clients page reads the online tooltip from here (ms).
            "lastOnline": client.last_online * 1000,
        }),
    );
    record.insert("createdAt".into(), json!(client.created_at * 1000));
    record.insert("updatedAt".into(), json!(client.updated_at * 1000));
    if let Some(creds) = creds {
        for key in [
            "id",
            "password",
            "flow",
            "auth",
            "privateKey",
            "publicKey",
            "preSharedKey",
            "allowedIPs",
            "keepAlive",
        ] {
            if let Some(value) = creds.get(key) {
                let target = if key == "id" { "uuid" } else { key };
                record.insert(target.into(), value.clone());
            }
        }
        if let Some(user) = creds.get("user") {
            record.insert("auth".into(), user.clone());
        }
        if let Some(pass) = creds.get("pass") {
            record.insert("password".into(), pass.clone());
        }
    }
    Value::Object(record)
}

fn merge_nested_client(params: &mut HashMap<String, String>) {
    let Some(raw) = params.get("client").cloned() else {
        return;
    };
    let Ok(Value::Object(object)) = serde_json::from_str::<Value>(&raw) else {
        return;
    };
    for (key, value) in object {
        params.entry(key).or_insert(match value {
            Value::String(text) => text,
            other => other.to_string(),
        });
    }
}

pub(super) async fn create_client_from_params(
    state: &AppState,
    params: &HashMap<String, String>,
) -> Result<(Client, Vec<i64>), String> {
    let email = params
        .get("email")
        .map(|value| value.trim().to_string())
        .filter(|value| !value.is_empty())
        .ok_or_else(|| "email is required".to_string())?;
    if db::clients::email_exists(&state.db, &email, None)
        .await
        .map_err(|err| err.to_string())?
    {
        return Err("邮箱已存在".into());
    }
    let inbound_ids = compat_inbound_ids(params, None);
    if inbound_ids.is_empty() {
        return Err("至少需要关联一个入站".into());
    }
    let mut settings =
        compat_client_settings(&state.db, params, &email, None, &inbound_ids).await?;
    ensure_sub_id(&mut settings);
    let input = db::clients::ClientInput {
        inbound_id: inbound_ids[0],
        email: email.clone(),
        enable: params
            .get("enable")
            .map(|value| value == "true" || value == "1")
            .unwrap_or(true),
        total: params
            .get("totalGB")
            .and_then(|value| value.parse().ok())
            .unwrap_or(0),
        expiry_time: params
            .get("expiryTime")
            .and_then(|value| value.parse().ok())
            .unwrap_or(0),
        settings,
        comment: params.get("comment").cloned().unwrap_or_default(),
        group_name: params.get("group").cloned().unwrap_or_default(),
        limit_ip: params
            .get("limitIp")
            .and_then(|value| value.parse().ok())
            .unwrap_or(0),
        limit_hwid: params
            .get("limitHwid")
            .and_then(|value| value.parse().ok())
            .unwrap_or(0),
        reset_days: params
            .get("reset")
            .and_then(|value| value.parse().ok())
            .unwrap_or(0),
    };
    let id = db::clients::create(&state.db, &input)
        .await
        .map_err(|err| err.to_string())?;
    db::client_inbounds::set_for_client(&state.db, id, &inbound_ids)
        .await
        .map_err(|err| err.to_string())?;
    let mut client = db::clients::get(&state.db, id)
        .await
        .map_err(|err| err.to_string())?
        .ok_or_else(|| "客户端不存在".to_string())?;
    client.inbound_ids = inbound_ids.clone();
    Ok((client, inbound_ids))
}

pub async fn client_add(State(state): State<AppState>, req: Request) -> AppResult<Json<Value>> {
    let mut params = read_params(req).await?;
    merge_nested_client(&mut params);
    let client = match create_client_from_params(&state, &params).await {
        Ok((client, _)) => client,
        Err(message) => return Ok(fail(message)),
    };
    if let Err(err) = service::apply(&state).await {
        return Ok(fail(format!("客户端已保存，但应用 Xray 配置失败：{err}")));
    }
    tracing::info!(email = %client.email, "client created");
    let msg = format!("已添加客户端「{}」", client.email);
    Ok(ok_msg(
        msg,
        serde_json::to_value(&client).unwrap_or_else(|_| json!({})),
    ))
}

pub async fn client_update(
    State(state): State<AppState>,
    Path(email): Path<String>,
    req: Request,
) -> AppResult<Json<Value>> {
    let existing = match db::clients::find_by_email(&state.db, &email).await? {
        Some(client) => client,
        None => return Ok(fail("客户端不存在")),
    };
    let existing_ids = db::client_inbounds::ids_for_client(&state.db, existing.id).await?;
    let mut params = read_params(req).await?;
    merge_nested_client(&mut params);
    let next_email = params
        .get("email")
        .map(|value| value.trim().to_string())
        .filter(|value| !value.is_empty())
        .unwrap_or_else(|| existing.email.clone());
    if next_email != existing.email
        && db::clients::email_exists(&state.db, &next_email, Some(existing.id)).await?
    {
        return Ok(fail("邮箱已存在"));
    }
    let inbound_ids = compat_inbound_ids(&params, Some(&existing_ids));
    if inbound_ids.is_empty() {
        return Ok(fail("至少需要关联一个入站"));
    }
    let mut settings = match compat_client_settings(
        &state.db,
        &params,
        &next_email,
        Some(&existing),
        &inbound_ids,
    )
    .await
    {
        Ok(settings) => settings,
        Err(message) => return Ok(fail(message)),
    };
    ensure_sub_id(&mut settings);
    let input = db::clients::ClientInput {
        inbound_id: inbound_ids[0],
        email: next_email,
        enable: params
            .get("enable")
            .map(|value| value == "true" || value == "1")
            .unwrap_or(existing.enable),
        total: params
            .get("totalGB")
            .and_then(|value| value.parse().ok())
            .unwrap_or(existing.total),
        expiry_time: params
            .get("expiryTime")
            .and_then(|value| value.parse().ok())
            .unwrap_or(existing.expiry_time),
        settings,
        comment: params.get("comment").cloned().unwrap_or(existing.comment),
        group_name: params.get("group").cloned().unwrap_or(existing.group_name),
        limit_ip: params
            .get("limitIp")
            .and_then(|value| value.parse().ok())
            .unwrap_or(existing.limit_ip),
        limit_hwid: params
            .get("limitHwid")
            .and_then(|value| value.parse().ok())
            .unwrap_or(existing.limit_hwid),
        reset_days: params
            .get("reset")
            .and_then(|value| value.parse().ok())
            .unwrap_or(existing.reset_days),
    };
    db::clients::update(&state.db, existing.id, &input).await?;
    db::client_inbounds::set_for_client(&state.db, existing.id, &inbound_ids).await?;
    if let Err(err) = service::apply(&state).await {
        return Ok(fail(format!("客户端已保存，但应用 Xray 配置失败：{err}")));
    }
    let mut client = db::clients::get(&state.db, existing.id)
        .await?
        .ok_or_else(|| crate::error::AppError::NotFound("客户端不存在".into()))?;
    client.inbound_ids = inbound_ids;
    tracing::info!(
        email = %client.email,
        previous_email = %existing.email,
        "client updated"
    );
    let msg = format!("已更新客户端「{}」", client.email);
    Ok(ok_msg(
        msg,
        serde_json::to_value(&client).unwrap_or_else(|_| json!({})),
    ))
}

pub async fn client_delete(
    State(state): State<AppState>,
    Path(email): Path<String>,
) -> AppResult<Json<Value>> {
    let Some(client) = db::clients::find_by_email(&state.db, &email).await? else {
        return Ok(fail("客户端不存在"));
    };
    db::clients::delete(&state.db, client.id).await?;
    if let Err(err) = service::apply(&state).await {
        return Ok(fail(format!("客户端已删除，但应用 Xray 配置失败：{err}")));
    }
    tracing::info!(email = %client.email, "client deleted");
    Ok(ok_msg(
        format!("已删除客户端「{}」", client.email),
        Value::Null,
    ))
}

fn compat_inbound_ids(params: &HashMap<String, String>, existing: Option<&[i64]>) -> Vec<i64> {
    let raw = params.get("inboundIds").or_else(|| params.get("inboundId"));
    let mut ids: Vec<i64> = Vec::new();
    if let Some(raw) = raw {
        let mut text = raw.trim().to_string();
        if let Ok(Value::String(inner)) = serde_json::from_str::<Value>(&text) {
            text = inner;
        }
        if let Ok(Value::Array(items)) = serde_json::from_str::<Value>(&text) {
            ids = items
                .iter()
                .filter_map(|item| {
                    item.as_i64()
                        .or_else(|| item.as_str().and_then(|value| value.parse().ok()))
                })
                .collect();
        } else {
            ids = text
                .split(',')
                .filter_map(|value| value.trim().parse().ok())
                .collect();
        }
    }
    if ids.is_empty() {
        if let Some(existing) = existing {
            ids = existing.to_vec();
        }
    }
    ids.sort_unstable();
    ids.dedup();
    ids
}

pub async fn client_get(
    State(state): State<AppState>,
    Path(email): Path<String>,
) -> AppResult<Json<Value>> {
    let Some(client) = db::clients::find_by_email(&state.db, &email).await? else {
        return Ok(fail("客户端不存在"));
    };
    let mut client = client;
    let ids = db::client_inbounds::ids_for_client(&state.db, client.id).await?;
    if !ids.is_empty() {
        client.inbound_ids = ids;
    }
    let speed = state
        .traffic_speeds
        .lock()
        .await
        .clients
        .get(&client.email)
        .copied();
    let current_month = crate::traffic::month_key(now());
    let monthly = db::client_traffic::month_for_client(&state.db, client.id, &current_month).await?;
    Ok(ok(json!({
        "client": client_record(&client, speed, monthly),
        "inboundIds": client.inbound_ids,
        "tunnelAllowedIPs": {},
    })))
}

pub async fn client_reset_traffic(
    State(state): State<AppState>,
    Path(email): Path<String>,
) -> AppResult<Json<Value>> {
    let Some(client) = db::clients::find_by_email(&state.db, &email).await? else {
        return Ok(fail("客户端不存在"));
    };
    db::clients::reset_traffic(&state.db, client.id).await?;
    Ok(ok_msg(
        format!("已重置客户端「{}」流量", client.email),
        Value::Null,
    ))
}

pub async fn clients_reset_all_traffic(State(state): State<AppState>) -> AppResult<Json<Value>> {
    for client in db::clients::list_all(&state.db).await? {
        db::clients::reset_traffic(&state.db, client.id).await?;
    }
    Ok(ok_msg("已重置全部客户端流量", Value::Null))
}
