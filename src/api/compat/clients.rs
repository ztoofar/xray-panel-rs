use std::collections::{HashMap, HashSet};

use axum::{
    body::to_bytes,
    extract::{Path, Query, Request, State},
    http::HeaderMap,
    Json,
};
use serde_json::{json, Map, Value};

use super::{fail, json_i64_list, json_string_list, ok, read_params, stored_settings};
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
            .map(|client| client_record(client, speeds.clients.get(&client.email).copied()))
            .collect(),
    )))
}

pub async fn clients_paged(
    State(state): State<AppState>,
    Query(query): Query<HashMap<String, String>>,
) -> AppResult<Json<Value>> {
    let mut clients = db::clients::list_all(&state.db).await?;
    let associations = db::client_inbounds::all(&state.db).await?;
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

    let online_emails: HashSet<String> =
        state.online_clients.lock().await.keys().cloned().collect();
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
            let used = client.up + client.down;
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
            "traffic" => (a.up + a.down).cmp(&(b.up + b.down)),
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
        .map(|client| client_record(client, speeds.clients.get(&client.email).copied()))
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
        (client.total - (client.up + client.down)).max(0)
    }
}

fn client_bucket(
    client: &Client,
    now_ms: i64,
    expire_diff_ms: i64,
    traffic_diff_bytes: i64,
) -> &'static str {
    let used = client.up + client.down;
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
    let online = state.online_clients.lock().await;
    let emails: Vec<String> = online.keys().cloned().collect();
    ok(json!(emails))
}

pub async fn clients_onlines_by_guid(State(state): State<AppState>) -> Json<Value> {
    let online = state.online_clients.lock().await;
    let emails: Vec<String> = online.keys().cloned().collect();
    // Local inbounds carry an empty originNodeGuid, so key the local bucket ''
    // (the frontend's node-key fallback).
    ok(json!({ "": emails }))
}

pub async fn clients_online_ips(State(state): State<AppState>) -> Json<Value> {
    let online = state.online_clients.lock().await;
    let mut out = Map::new();
    for (email, user) in online.iter() {
        if !user.ips.is_empty() {
            let ips: Vec<&str> = user.ips.iter().map(|entry| entry.ip.as_str()).collect();
            out.insert(email.clone(), json!(ips));
        }
    }
    ok(Value::Object(out))
}

pub async fn clients_online_inbounds(State(state): State<AppState>) -> Json<Value> {
    let online = state.online_clients.lock().await;
    let mut out = Map::new();
    for (email, user) in online.iter() {
        if !user.inbounds.is_empty() {
            out.insert(email.clone(), json!(user.inbounds));
        }
    }
    ok(Value::Object(out))
}

pub async fn clients_active_inbounds(State(state): State<AppState>) -> Json<Value> {
    let tags = state.active_inbounds.lock().await.clone();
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

pub(super) fn client_record(client: &Client, speed: Option<SpeedSample>) -> Value {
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

async fn create_client_from_params(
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
    Ok(ok(
        serde_json::to_value(&client).unwrap_or_else(|_| json!({}))
    ))
}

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
    Ok(ok(json!({ "created": created, "skipped": skipped })))
}

pub(super) fn portable_client_record(client: &Client) -> Value {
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

pub(super) fn portable_inbound_ids(value: Option<&Value>) -> Vec<i64> {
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

pub(super) fn portable_settings(client: &Map<String, Value>) -> Value {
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
    Ok(ok(json!({ "created": created, "skipped": skipped })))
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
    Ok(ok(
        serde_json::to_value(&client).unwrap_or_else(|_| json!({}))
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
    Ok(ok(Value::Null))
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

pub(super) async fn compat_client_settings(
    db: &sqlx::SqlitePool,
    params: &HashMap<String, String>,
    email: &str,
    existing: Option<&Client>,
    inbound_ids: &[i64],
) -> Result<Value, String> {
    let mut map = existing
        .and_then(|client| client.settings.0.as_object().cloned())
        .unwrap_or_default();
    for (param, key) in [
        ("uuid", "id"),
        ("flow", "flow"),
        ("password", "password"),
        ("privateKey", "privateKey"),
        ("publicKey", "publicKey"),
        ("preSharedKey", "preSharedKey"),
    ] {
        if let Some(value) = params.get(param).filter(|value| !value.is_empty()) {
            map.insert(key.to_string(), json!(value));
        }
    }
    for (param, key) in [("allowedIPs", "allowedIPs"), ("keepAlive", "keepAlive")] {
        if let Some(raw) = params.get(param).filter(|value| !value.is_empty()) {
            let value = serde_json::from_str::<Value>(raw).unwrap_or_else(|_| json!(raw));
            map.insert(key.to_string(), value);
        }
    }
    if let Some(auth) = params.get("auth").filter(|value| !value.is_empty()) {
        map.insert("user".into(), json!(auth));
        if let Some(password) = params.get("password").filter(|value| !value.is_empty()) {
            map.insert("pass".into(), json!(password));
        }
    }

    for inbound_id in inbound_ids {
        let inbound = db::inbounds::get(db, *inbound_id)
            .await
            .map_err(|err| err.to_string())?
            .ok_or_else(|| format!("入站不存在: {inbound_id}"))?;
        match inbound.protocol.as_str() {
            "vless" | "vmess" => {
                let missing = map
                    .get("id")
                    .and_then(Value::as_str)
                    .is_none_or(str::is_empty);
                if missing {
                    map.insert("id".into(), json!(uuid::Uuid::new_v4().to_string()));
                }
            }
            "trojan" => {
                if map
                    .get("password")
                    .and_then(Value::as_str)
                    .is_none_or(str::is_empty)
                {
                    map.insert("password".into(), json!(random_alnum(20)));
                }
            }
            "shadowsocks" => {
                if map
                    .get("password")
                    .and_then(Value::as_str)
                    .is_none_or(str::is_empty)
                {
                    let method = inbound
                        .settings
                        .0
                        .get("method")
                        .and_then(Value::as_str)
                        .unwrap_or("2022-blake3-aes-128-gcm");
                    let bytes = if method.contains("256") { 32 } else { 16 };
                    map.insert("password".into(), json!(random_b64(bytes)));
                }
            }
            "http" | "mixed" => {
                if map
                    .get("user")
                    .and_then(Value::as_str)
                    .is_none_or(str::is_empty)
                {
                    map.insert("user".into(), json!(email));
                }
                if map
                    .get("pass")
                    .and_then(Value::as_str)
                    .is_none_or(str::is_empty)
                {
                    map.insert("pass".into(), json!(random_alnum(16)));
                }
            }
            "hysteria" => {
                if let Some(auth) = params.get("auth").filter(|value| !value.is_empty()) {
                    map.insert("auth".into(), json!(auth));
                }
                if map
                    .get("auth")
                    .and_then(Value::as_str)
                    .is_none_or(str::is_empty)
                {
                    map.insert("auth".into(), json!(random_alnum(16)));
                }
            }
            "wireguard" => {
                let used: Vec<String> = db::clients::list_by_inbound(db, *inbound_id)
                    .await
                    .unwrap_or_default()
                    .iter()
                    .flat_map(|client| {
                        client
                            .settings
                            .0
                            .get("allowedIPs")
                            .and_then(Value::as_array)
                            .into_iter()
                            .flatten()
                            .filter_map(Value::as_str)
                            .map(str::to_string)
                            .collect::<Vec<_>>()
                    })
                    .collect();
                ensure_wireguard_credentials(&mut map, &inbound.settings.0, &used);
            }
            "masque"
                if map
                    .get("password")
                    .and_then(Value::as_str)
                    .is_none_or(str::is_empty) =>
            {
                map.insert("password".into(), json!(random_alnum(16)));
            }
            _ => {}
        }
    }
    Ok(Value::Object(map))
}

pub(super) fn ensure_sub_id(settings: &mut Value) {
    let Some(object) = settings.as_object_mut() else {
        return;
    };
    let missing = object
        .get("subId")
        .and_then(Value::as_str)
        .is_none_or(str::is_empty);
    if missing {
        object.insert("subId".into(), json!(random_alnum(16).to_ascii_lowercase()));
    }
}

pub(super) fn random_alnum(len: usize) -> String {
    use rand::{distributions::Alphanumeric, Rng};
    rand::thread_rng()
        .sample_iter(&Alphanumeric)
        .take(len)
        .map(char::from)
        .collect()
}

pub(super) fn random_b64(len: usize) -> String {
    use base64::{engine::general_purpose::STANDARD, Engine as _};
    use rand::RngCore;
    let mut buffer = vec![0u8; len];
    rand::rngs::OsRng.fill_bytes(&mut buffer);
    STANDARD.encode(buffer)
}

pub(super) fn wireguard_keypair() -> (String, String) {
    use base64::{engine::general_purpose::STANDARD, Engine as _};
    use rand::RngCore;
    use x25519_dalek::{PublicKey, StaticSecret};
    let mut bytes = [0u8; 32];
    rand::rngs::OsRng.fill_bytes(&mut bytes);
    bytes[0] &= 248;
    bytes[31] &= 127;
    bytes[31] |= 64;
    let secret = StaticSecret::from(bytes);
    let public = PublicKey::from(&secret);
    (STANDARD.encode(bytes), STANDARD.encode(public.as_bytes()))
}

pub(super) fn wireguard_public_from_private(private_key: &str) -> Option<String> {
    use base64::{engine::general_purpose::STANDARD, Engine as _};
    use x25519_dalek::{PublicKey, StaticSecret};
    let bytes = STANDARD.decode(private_key).ok()?;
    let array: [u8; 32] = bytes.try_into().ok()?;
    Some(STANDARD.encode(PublicKey::from(&StaticSecret::from(array)).as_bytes()))
}

pub(super) fn ipv4_number(text: &str) -> Option<u32> {
    let mut octets = text.split('.');
    let mut value = 0u32;
    for _ in 0..4 {
        let octet: u32 = octets.next()?.parse().ok()?;
        if octet > 255 {
            return None;
        }
        value = (value << 8) | octet;
    }
    if octets.next().is_some() {
        return None;
    }
    Some(value)
}

pub(super) fn ipv4_text(value: u32) -> String {
    format!(
        "{}.{}.{}.{}",
        (value >> 24) & 0xff,
        (value >> 16) & 0xff,
        (value >> 8) & 0xff,
        value & 0xff
    )
}

// Mirrors 3x-ui: allocate the next free tunnel address inside the inbound's
// configured subnet (default 10.0.0.0/24), skipping the network and gateway.
pub(super) fn allocate_wireguard_ip(settings: &Value, used: &[String]) -> String {
    let base = settings
        .get("subnetIp")
        .and_then(Value::as_str)
        .filter(|value| !value.is_empty())
        .unwrap_or("10.0.0.0");
    let cidr = settings
        .get("subnetCidr")
        .and_then(Value::as_i64)
        .unwrap_or(24)
        .clamp(8, 30) as u32;
    let network = ipv4_number(base).unwrap_or(0x0a00_0000) & (u32::MAX << (32 - cidr));
    let size = 1u32 << (32 - cidr);
    let used: std::collections::HashSet<u32> = used
        .iter()
        .filter_map(|entry| entry.split('/').next().and_then(ipv4_number))
        .collect();
    for offset in 2..size.saturating_sub(1) {
        let candidate = network.wrapping_add(offset);
        if !used.contains(&candidate) {
            return format!("{}/32", ipv4_text(candidate));
        }
    }
    format!("{}/32", ipv4_text(network.wrapping_add(2)))
}

pub(super) fn ensure_wireguard_credentials(
    client: &mut Map<String, Value>,
    inbound_settings: &Value,
    used: &[String],
) {
    let private = client
        .get("privateKey")
        .and_then(Value::as_str)
        .filter(|value| !value.is_empty())
        .map(str::to_string);
    let (private_key, public_key) = match private {
        Some(private_key) => {
            let public = client
                .get("publicKey")
                .and_then(Value::as_str)
                .filter(|value| !value.is_empty())
                .map(str::to_string)
                .or_else(|| wireguard_public_from_private(&private_key))
                .unwrap_or_default();
            (private_key, public)
        }
        None => wireguard_keypair(),
    };
    client.insert("privateKey".into(), json!(private_key));
    client.insert("publicKey".into(), json!(public_key));
    let has_allowed = client
        .get("allowedIPs")
        .and_then(Value::as_array)
        .is_some_and(|values| !values.is_empty());
    if !has_allowed {
        client.insert(
            "allowedIPs".into(),
            json!([allocate_wireguard_ip(inbound_settings, used)]),
        );
    }
    client.entry("keepAlive").or_insert_with(|| json!(0));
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
    Ok(ok(json!({
        "client": client_record(&client, speed),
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
    Ok(ok(Value::Null))
}

pub async fn clients_reset_all_traffic(State(state): State<AppState>) -> AppResult<Json<Value>> {
    for client in db::clients::list_all(&state.db).await? {
        db::clients::reset_traffic(&state.db, client.id).await?;
    }
    Ok(ok(Value::Null))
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
    Ok(ok(set_clients_enable(&state, &emails, true).await?))
}

pub async fn clients_bulk_disable(
    State(state): State<AppState>,
    req: Request,
) -> AppResult<Json<Value>> {
    let params = read_params(req).await?;
    let emails = json_string_list(&params, "emails");
    Ok(ok(set_clients_enable(&state, &emails, false).await?))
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
    Ok(ok(json!({ "affected": affected, "deleted": affected })))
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
    Ok(ok(json!({ "affected": affected })))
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
    Ok(ok(attach_emails(&state, &emails, &ids, true).await?))
}

pub async fn clients_bulk_detach(
    State(state): State<AppState>,
    req: Request,
) -> AppResult<Json<Value>> {
    let params = read_params(req).await?;
    let emails = json_string_list(&params, "emails");
    let ids = json_i64_list(&params, "inboundIds");
    Ok(ok(attach_emails(&state, &emails, &ids, false).await?))
}

pub async fn client_attach(
    State(state): State<AppState>,
    Path(email): Path<String>,
    req: Request,
) -> AppResult<Json<Value>> {
    let params = read_params(req).await?;
    let ids = json_i64_list(&params, "inboundIds");
    Ok(ok(attach_emails(&state, &[email], &ids, true).await?))
}

pub async fn client_detach(
    State(state): State<AppState>,
    Path(email): Path<String>,
    req: Request,
) -> AppResult<Json<Value>> {
    let params = read_params(req).await?;
    let ids = json_i64_list(&params, "inboundIds");
    Ok(ok(attach_emails(&state, &[email], &ids, false).await?))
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
    Ok(ok(json!({ "affected": affected })))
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
    Ok(ok(json!({ "affected": affected })))
}

pub async fn clients_del_depleted(State(state): State<AppState>) -> AppResult<Json<Value>> {
    let deleted = db::clients::delete_depleted(&state.db).await?;
    db::client_inbounds::delete_orphans(&state.db).await?;
    if deleted > 0 {
        let _ = service::apply(&state).await;
    }
    Ok(ok(json!({ "deleted": deleted })))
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
    Ok(ok(json!({ "deleted": deleted })))
}
