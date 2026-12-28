use std::collections::{HashMap, HashSet};

use axum::{
    extract::{Path, Request, State},
    http::HeaderMap,
    Json,
};
use serde_json::{json, Map, Value};

use super::{
    clients::{ensure_sub_id, ensure_wireguard_credentials, random_alnum, random_b64},
    fail, form_bool, json_i64_list, ok, ok_msg, read_params,
};
use crate::{
    db::{
        self,
        models::{Client, Inbound},
    },
    error::AppResult,
    service,
    state::AppState,
    xray::link::client_link,
};
pub async fn inbounds_slim(State(state): State<AppState>) -> AppResult<Json<Value>> {
    let inbounds = db::inbounds::list(&state.db).await?;
    let clients = db::clients::list_all(&state.db).await?;
    let associations = db::client_inbounds::all(&state.db).await?;
    let mut members: HashMap<i64, Vec<&Client>> = HashMap::new();
    for client in &clients {
        let ids = associations
            .get(&client.id)
            .cloned()
            .unwrap_or_else(|| vec![client.inbound_id]);
        for id in ids {
            members.entry(id).or_default().push(client);
        }
    }
    let speeds = state.traffic_speeds.lock().await;
    Ok(ok(Value::Array(
        inbounds
            .iter()
            .map(|inbound| {
                let members = members.get(&inbound.id).cloned().unwrap_or_default();
                let settings = inject_clients(inbound, &members);
                let speed = speeds
                    .inbounds
                    .get(&inbound.tag)
                    .copied()
                    .unwrap_or_default();
                let stats: Vec<Value> = members
                    .iter()
                    .map(|client| {
                        json!({
                            "id": client.id,
                            "inboundId": inbound.id,
                            "enable": client.enable,
                            "email": client.email,
                            "up": client.up,
                            "down": client.down,
                            "expiryTime": client.expiry_time,
                            "total": client.total,
                            "reset": 0,
                        })
                    })
                    .collect();
                json!({
                    "id": inbound.id,
                    "remark": inbound.remark,
                    "tag": inbound.tag,
                    "protocol": inbound.protocol,
                    "port": inbound.port,
                    "listen": inbound.listen,
                    "enable": inbound.enable,
                    "up": inbound.up,
                    "down": inbound.down,
                    "upSpeed": speed.up,
                    "downSpeed": speed.down,
                    "total": inbound.total,
                    "expiryTime": inbound.expiry_time,
                    "settings": settings.to_string(),
                    "streamSettings": inbound.stream_settings.0.to_string(),
                    "sniffing": inbound.sniffing.0.to_string(),
                    "clientStats": stats,
                    "nodeId": Value::Null,
                    "originNodeGuid": "",
                    "shareAddrStrategy": inbound.share_addr_strategy,
                    "shareAddr": inbound.share_addr,
                    "subSortIndex": inbound.sub_sort_index,
                    "excludeFromSub": inbound.exclude_from_sub,
                    "disableFlow": inbound.disable_flow,
                })
            })
            .collect(),
    )))
}

pub async fn inbounds_list(State(state): State<AppState>) -> AppResult<Json<Value>> {
    let inbounds = db::inbounds::list(&state.db).await?;
    let clients = db::clients::list_all(&state.db).await?;
    let associations = db::client_inbounds::all(&state.db).await?;
    let mut members: HashMap<i64, Vec<&Client>> = HashMap::new();
    for client in &clients {
        let ids = associations
            .get(&client.id)
            .cloned()
            .unwrap_or_else(|| vec![client.inbound_id]);
        for id in ids {
            members.entry(id).or_default().push(client);
        }
    }
    Ok(ok(Value::Array(
        inbounds
            .iter()
            .map(|inbound| {
                inbound_view(
                    inbound,
                    members.get(&inbound.id).map(Vec::as_slice).unwrap_or(&[]),
                )
            })
            .collect(),
    )))
}

pub async fn inbound_get(
    State(state): State<AppState>,
    Path(id): Path<i64>,
) -> AppResult<Json<Value>> {
    let inbound = db::inbounds::get(&state.db, id)
        .await?
        .ok_or_else(|| crate::error::AppError::NotFound("入站不存在".into()))?;
    let clients = db::clients::list_by_inbound(&state.db, id).await?;
    let members: Vec<&Client> = clients.iter().collect();
    Ok(ok(inbound_view(&inbound, &members)))
}

pub async fn inbounds_options(State(state): State<AppState>) -> AppResult<Json<Value>> {
    let inbounds = db::inbounds::list(&state.db).await?;
    Ok(ok(Value::Array(
        inbounds.iter().map(inbound_option).collect(),
    )))
}

// The clients page drops inbounds whose `enable` is falsy from the attach
// picker, so every field 3x-ui's InboundOption marks required must be present.
pub(super) fn inbound_option(inbound: &Inbound) -> Value {
    let settings = &inbound.settings.0;
    let stream = &inbound.stream_settings.0;
    let network = stream
        .get("network")
        .and_then(Value::as_str)
        .unwrap_or("tcp");
    let security = stream
        .get("security")
        .and_then(Value::as_str)
        .unwrap_or("none");
    let tls_flow_capable = inbound.protocol == "vless"
        && network == "tcp"
        && (security == "tls" || security == "reality");
    let ss_method = if inbound.protocol == "shadowsocks" {
        settings.get("method").and_then(Value::as_str).unwrap_or("")
    } else {
        ""
    };
    json!({
        "id": inbound.id,
        "remark": inbound.remark,
        "tag": inbound.tag,
        "protocol": inbound.protocol,
        "port": inbound.port,
        "enable": inbound.enable,
        "network": network,
        "security": security,
        "tlsFlowCapable": tls_flow_capable,
        "ssMethod": ss_method,
        "listen": inbound.listen,
        "nodeId": Value::Null,
        "shareAddrStrategy": "node",
        "shareAddr": "",
    })
}

pub async fn inbounds_import(
    State(state): State<AppState>,
    req: Request,
) -> AppResult<Json<Value>> {
    let params = read_params(req).await?;
    let Some(raw) = params.get("data") else {
        return Ok(fail("缺少 data 参数"));
    };
    let parsed: Value = match serde_json::from_str(raw) {
        Ok(value) => value,
        Err(err) => return Ok(fail(format!("入站 JSON 无效：{err}"))),
    };
    let Some(object) = parsed.as_object() else {
        return Ok(fail("入站数据必须为 JSON 对象"));
    };
    let mut flat = HashMap::new();
    for (key, value) in object {
        let text = match value {
            Value::String(text) => text.clone(),
            Value::Null => continue,
            other => other.to_string(),
        };
        flat.insert(key.clone(), text);
    }
    let mut input = match inbound_input_from_params(&flat) {
        Ok(input) => input,
        Err(message) => return Ok(fail(message)),
    };
    if db::inbounds::tag_exists(&state.db, &input.tag, None).await? {
        return Ok(fail(format!("标签已存在：{}", input.tag)));
    }
    let settings = input.settings.clone();
    let managed = managed_protocol(&input.protocol);
    if managed {
        if let Some(settings) = input.settings.as_object_mut() {
            settings.remove("clients");
            settings.remove("accounts");
        }
    }
    // Shared clients keep the counters from their first import (3x-ui).
    let existing_emails: HashSet<String> = db::clients::list_all(&state.db)
        .await?
        .into_iter()
        .map(|client| client.email)
        .collect();
    let id = db::inbounds::create(&state.db, &input).await?;
    if managed {
        sync_clients_from_settings(&state, id, &input.protocol, &settings, true).await?;
        // 3x-ui import brings every client back enabled.
        for client in db::clients::list_by_inbound(&state.db, id).await? {
            if !client.enable {
                db::clients::set_enable(&state.db, client.id, true).await?;
            }
        }
    }
    let inbound_up = object.get("up").and_then(Value::as_i64).unwrap_or(0).max(0);
    let inbound_down = object
        .get("down")
        .and_then(Value::as_i64)
        .unwrap_or(0)
        .max(0);
    if inbound_up != 0 || inbound_down != 0 {
        db::inbounds::add_traffic(&state.db, id, inbound_up, inbound_down, 0, 0).await?;
    }
    // 3x-ui imports the exported traffic counters alongside the inbound.
    if let Some(stats) = object.get("clientStats").and_then(Value::as_array) {
        for stat in stats {
            let Some(email) = stat.get("email").and_then(Value::as_str) else {
                continue;
            };
            if existing_emails.contains(email) {
                continue;
            }
            let Some(client) = db::clients::find_by_email(&state.db, email).await? else {
                continue;
            };
            let up = stat.get("up").and_then(Value::as_i64).unwrap_or(0).max(0);
            let down = stat.get("down").and_then(Value::as_i64).unwrap_or(0).max(0);
            if up != 0 || down != 0 {
                db::clients::add_traffic(&state.db, client.id, up, down, 0, 0, 0).await?;
            }
        }
    }
    if let Err(err) = service::apply(&state).await {
        return Ok(fail(format!("入站已保存，但应用 Xray 配置失败：{err}")));
    }
    Ok(ok_msg(
        format!("已导入入站「{}」", input.tag),
        json!({ "id": id }),
    ))
}

pub async fn inbound_add(State(state): State<AppState>, req: Request) -> AppResult<Json<Value>> {
    let params = read_params(req).await?;
    let input = match inbound_input_from_params(&params) {
        Ok(input) => input,
        Err(message) => return Ok(fail(message)),
    };
    let settings = input.settings.clone();
    let managed = managed_protocol(&input.protocol);
    let mut input = input;
    if managed {
        if let Some(object) = input.settings.as_object_mut() {
            object.remove("clients");
            object.remove("accounts");
        }
    }
    let id = db::inbounds::create(&state.db, &input).await?;
    if managed {
        sync_clients_from_settings(&state, id, &input.protocol, &settings, true).await?;
    }
    if let Err(err) = service::apply(&state).await {
        return Ok(fail(format!("入站已保存，但应用 Xray 配置失败：{err}")));
    }
    tracing::info!(
        inbound_id = id,
        tag = %input.tag,
        protocol = %input.protocol,
        "inbound created"
    );
    Ok(ok_msg(
        format!("已添加入站「{}」", input.tag),
        json!({ "id": id }),
    ))
}

pub async fn inbound_update(
    State(state): State<AppState>,
    Path(id): Path<i64>,
    req: Request,
) -> AppResult<Json<Value>> {
    let existing = db::inbounds::get(&state.db, id)
        .await?
        .ok_or_else(|| crate::error::AppError::NotFound("入站不存在".into()))?;
    let params = read_params(req).await?;
    let mut input = match inbound_input_from_params(&params) {
        Ok(input) => input,
        Err(message) => return Ok(fail(message)),
    };
    input.user_id = existing.user_id;
    if input.tag.is_empty() {
        input.tag = existing.tag.clone();
    }
    let settings = input.settings.clone();
    let managed = managed_protocol(&input.protocol);
    let has_clients = managed
        && (settings.get("clients").and_then(Value::as_array).is_some()
            || settings.get("accounts").and_then(Value::as_array).is_some());
    if has_clients {
        if let Some(object) = input.settings.as_object_mut() {
            object.remove("clients");
            object.remove("accounts");
        }
    }
    db::inbounds::update(&state.db, id, &input).await?;
    if has_clients {
        sync_clients_from_settings(&state, id, &input.protocol, &settings, true).await?;
    }
    if let Err(err) = service::apply(&state).await {
        return Ok(fail(format!("入站已保存，但应用 Xray 配置失败：{err}")));
    }
    tracing::info!(
        inbound_id = id,
        tag = %input.tag,
        protocol = %input.protocol,
        "inbound updated"
    );
    Ok(ok_msg(
        format!("已更新入站「{}」", input.tag),
        json!({ "id": id }),
    ))
}

pub async fn inbound_delete(
    State(state): State<AppState>,
    Path(id): Path<i64>,
) -> AppResult<Json<Value>> {
    db::inbounds::delete(&state.db, id).await?;
    db::client_inbounds::delete_orphans(&state.db).await?;
    if let Err(err) = service::apply(&state).await {
        return Ok(fail(format!("入站已删除，但应用 Xray 配置失败：{err}")));
    }
    tracing::info!(inbound_id = id, "inbound deleted");
    Ok(ok_msg("已删除入站", Value::Null))
}

pub async fn inbound_set_enable(
    State(state): State<AppState>,
    Path(id): Path<i64>,
    req: Request,
) -> AppResult<Json<Value>> {
    let params = read_params(req).await?;
    let enable = params
        .get("enable")
        .map(|value| value == "true" || value == "1")
        .unwrap_or(false);
    db::inbounds::set_enable(&state.db, id, enable).await?;
    if let Err(err) = service::apply(&state).await {
        return Ok(fail(format!("入站已更新，但应用 Xray 配置失败：{err}")));
    }
    tracing::info!(inbound_id = id, enable, "inbound toggled");
    let msg = if enable {
        "已启用入站"
    } else {
        "已禁用入站"
    };
    Ok(ok_msg(msg, Value::Null))
}

pub(super) fn inbound_view(inbound: &Inbound, members: &[&Client]) -> Value {
    let settings = inject_clients(inbound, members);
    let stats: Vec<Value> = members
        .iter()
        .map(|client| {
            json!({
                "id": client.id,
                "inboundId": client.inbound_id,
                "enable": client.enable,
                "email": client.email,
                "up": client.up,
                "down": client.down,
                "expiryTime": client.expiry_time,
                "total": client.total,
                "reset": 0,
            })
        })
        .collect();

    json!({
        "id": inbound.id,
        "userId": inbound.user_id,
        "up": inbound.up,
        "down": inbound.down,
        "total": inbound.total,
        "remark": inbound.remark,
        "subSortIndex": inbound.sub_sort_index,
        "excludeFromSub": inbound.exclude_from_sub,
        "enable": inbound.enable,
        "expiryTime": inbound.expiry_time,
        "trafficReset": inbound.traffic_reset,
        "trafficResetDay": inbound.traffic_reset_day,
        "lastTrafficResetTime": inbound.last_traffic_reset_time,
        "listen": inbound.listen,
        "port": inbound.port,
        "protocol": inbound.protocol,
        "settings": settings.to_string(),
        "streamSettings": inbound.stream_settings.0.to_string(),
        "tag": inbound.tag,
        "sniffing": inbound.sniffing.0.to_string(),
        "clientStats": stats,
        "nodeId": Value::Null,
        "shareAddrStrategy": inbound.share_addr_strategy,
        "shareAddr": inbound.share_addr,
        "disableFlow": inbound.disable_flow,
        "originNodeGuid": "",
        "fallbackParent": Value::Null,
    })
}

pub(super) fn inject_clients(inbound: &Inbound, clients: &[&Client]) -> Value {
    let mut settings = inbound.settings.0.clone();
    let Some(object) = settings.as_object_mut() else {
        return settings;
    };
    match inbound.protocol.as_str() {
        "vless" | "vmess" => {
            let list: Vec<Value> = clients
                .iter()
                .map(|client| {
                    let creds = client.settings.0.as_object();
                    let mut entry = Map::new();
                    entry.insert(
                        "id".into(),
                        creds
                            .and_then(|c| c.get("id"))
                            .cloned()
                            .unwrap_or(json!("")),
                    );
                    entry.insert("email".into(), json!(client.email));
                    entry.insert("enable".into(), json!(client.enable));
                    if inbound.protocol == "vless" {
                        if let Some(flow) =
                            creds.and_then(|c| c.get("flow")).and_then(Value::as_str)
                        {
                            if !flow.is_empty() {
                                entry.insert("flow".into(), json!(flow));
                            }
                        }
                    } else {
                        entry.insert(
                            "alterId".into(),
                            creds
                                .and_then(|c| c.get("alterId"))
                                .cloned()
                                .unwrap_or(json!(0)),
                        );
                        entry.insert(
                            "security".into(),
                            creds
                                .and_then(|c| c.get("security"))
                                .cloned()
                                .unwrap_or(json!("auto")),
                        );
                    }
                    Value::Object(entry)
                })
                .collect();
            object.insert("clients".into(), Value::Array(list));
        }
        "trojan" => {
            let list: Vec<Value> = clients
                .iter()
                .map(|client| {
                    json!({
                        "password": client.settings.0.get("password").cloned().unwrap_or(json!("")),
                        "email": client.email,
                        "enable": client.enable,
                    })
                })
                .collect();
            object.insert("clients".into(), Value::Array(list));
        }
        "shadowsocks" => {
            let method = object
                .get("method")
                .and_then(Value::as_str)
                .unwrap_or("2022-blake3-aes-128-gcm")
                .to_string();
            let list: Vec<Value> = clients
                .iter()
                .map(|client| {
                    json!({
                        "method": method,
                        "password": client.settings.0.get("password").cloned().unwrap_or(json!("")),
                        "email": client.email,
                        "enable": client.enable,
                    })
                })
                .collect();
            object.insert("clients".into(), Value::Array(list));
        }
        "http" | "mixed" => {
            let list: Vec<Value> = clients
                .iter()
                .map(|client| {
                    let creds = client.settings.0.as_object();
                    json!({
                        "user": creds.and_then(|c| c.get("user")).cloned().unwrap_or(json!(client.email)),
                        "pass": creds.and_then(|c| c.get("pass")).cloned().unwrap_or(json!("")),
                    })
                })
                .collect();
            object.insert("accounts".into(), Value::Array(list));
        }
        "hysteria" => {
            let list: Vec<Value> = clients
                .iter()
                .map(|client| {
                    let creds = client.settings.0.as_object();
                    json!({
                        "auth": creds.and_then(|c| c.get("auth")).cloned().unwrap_or(json!("")),
                        "email": client.email,
                        "enable": client.enable,
                    })
                })
                .collect();
            object.insert("clients".into(), Value::Array(list));
        }
        "wireguard" => {
            let list: Vec<Value> = clients
                .iter()
                .map(|client| {
                    let creds = client.settings.0.as_object();
                    json!({
                        "email": client.email,
                        "enable": client.enable,
                        "privateKey": creds.and_then(|c| c.get("privateKey")).cloned().unwrap_or(json!("")),
                        "publicKey": creds.and_then(|c| c.get("publicKey")).cloned().unwrap_or(json!("")),
                        "preSharedKey": creds.and_then(|c| c.get("preSharedKey")).cloned().unwrap_or(json!("")),
                        "allowedIPs": creds.and_then(|c| c.get("allowedIPs")).cloned().unwrap_or(json!([])),
                        "keepAlive": creds.and_then(|c| c.get("keepAlive")).cloned().unwrap_or(json!(0)),
                    })
                })
                .collect();
            object.insert("clients".into(), Value::Array(list));
        }
        "masque" => {
            let list: Vec<Value> = clients
                .iter()
                .map(|client| {
                    let creds = client.settings.0.as_object();
                    json!({
                        "password": creds.and_then(|c| c.get("password")).cloned().unwrap_or(json!("")),
                        "email": client.email,
                        "enable": client.enable,
                    })
                })
                .collect();
            object.insert("clients".into(), Value::Array(list));
        }
        _ => return settings,
    }
    settings
}

pub(super) fn inbound_input_from_params(
    params: &HashMap<String, String>,
) -> Result<db::inbounds::InboundInput, String> {
    let protocol = params
        .get("protocol")
        .map(|value| value.trim().to_ascii_lowercase())
        .unwrap_or_default();
    if protocol.is_empty() {
        return Err("缺少协议".into());
    }
    if !crate::xray::config::is_xray_inbound(&protocol) {
        return Err(format!("不支持的协议：{protocol}"));
    }
    let port = params
        .get("port")
        .and_then(|value| value.parse::<i64>().ok())
        .ok_or_else(|| "port is required".to_string())?;
    if !(1..=65535).contains(&port) {
        return Err("端口必须为 1-65535".into());
    }
    let settings = match params
        .get("settings")
        .filter(|value| !value.trim().is_empty())
    {
        Some(raw) => serde_json::from_str::<Value>(raw)
            .map_err(|err| format!("settings 不是有效的 JSON：{err}"))?,
        None => json!({}),
    };
    if !settings.is_object() {
        return Err("settings 必须为 JSON 对象".into());
    }
    let stream_settings = match params
        .get("streamSettings")
        .filter(|value| !value.trim().is_empty())
    {
        Some(raw) => serde_json::from_str::<Value>(raw)
            .map_err(|err| format!("streamSettings 不是有效的 JSON：{err}"))?,
        None => json!({ "network": "tcp" }),
    };
    if !stream_settings.is_object() {
        return Err("streamSettings 必须为 JSON 对象".into());
    }
    let sniffing = match params
        .get("sniffing")
        .filter(|value| !value.trim().is_empty())
    {
        Some(raw) => serde_json::from_str::<Value>(raw)
            .map_err(|err| format!("sniffing 不是有效的 JSON：{err}"))?,
        None => json!({}),
    };
    if !sniffing.is_object() {
        return Err("sniffing 必须为 JSON 对象".into());
    }
    let tag = params
        .get("tag")
        .map(|value| value.trim().to_string())
        .filter(|value| !value.is_empty())
        .unwrap_or_else(|| format!("in-{protocol}-{port}"));
    if tag == "api" {
        return Err("标签 \"api\" 为保留名称".into());
    }
    let traffic_reset = params
        .get("trafficReset")
        .cloned()
        .unwrap_or_else(|| "never".into());
    let sub_sort_index = params
        .get("subSortIndex")
        .and_then(|value| value.parse::<i64>().ok())
        .filter(|value| *value != 0)
        .unwrap_or(1);
    let share_addr_strategy = params
        .get("shareAddrStrategy")
        .map(String::as_str)
        .filter(|value| matches!(*value, "node" | "listen" | "custom"))
        .unwrap_or("node")
        .to_string();
    Ok(db::inbounds::InboundInput {
        user_id: 1,
        remark: params.get("remark").cloned().unwrap_or_default(),
        sub_sort_index,
        exclude_from_sub: form_bool(params.get("excludeFromSub")),
        enable: params
            .get("enable")
            .map(|value| value == "true" || value == "1")
            .unwrap_or(true),
        expiry_time: params
            .get("expiryTime")
            .and_then(|value| value.parse().ok())
            .unwrap_or(0),
        total: params
            .get("total")
            .and_then(|value| value.parse().ok())
            .unwrap_or(0),
        traffic_reset,
        traffic_reset_day: params
            .get("trafficResetDay")
            .and_then(|value| value.parse().ok())
            .unwrap_or(1),
        listen: params.get("listen").cloned().unwrap_or_default(),
        port,
        protocol,
        settings,
        stream_settings,
        sniffing,
        tag,
        share_addr_strategy,
        share_addr: params.get("shareAddr").cloned().unwrap_or_default(),
        disable_flow: form_bool(params.get("disableFlow")),
    })
}

// protocols whose clients live in the panel clients table
pub(super) fn managed_protocol(protocol: &str) -> bool {
    matches!(
        protocol,
        "vless"
            | "vmess"
            | "trojan"
            | "shadowsocks"
            | "http"
            | "mixed"
            | "wireguard"
            | "hysteria"
            | "masque"
    )
}

pub(crate) async fn sync_clients_from_settings(
    state: &AppState,
    inbound_id: i64,
    protocol: &str,
    settings: &Value,
    replace: bool,
) -> AppResult<()> {
    if !managed_protocol(protocol) {
        return Ok(());
    }
    let mut entries: Vec<Value> = match protocol {
        "http" | "mixed" => settings
            .get("accounts")
            .and_then(Value::as_array)
            .cloned()
            .unwrap_or_default(),
        _ => settings
            .get("clients")
            .and_then(Value::as_array)
            .cloned()
            .unwrap_or_default(),
    };
    if protocol == "wireguard" {
        let mut used: Vec<String> = entries
            .iter()
            .filter_map(|entry| entry.get("allowedIPs").and_then(Value::as_array))
            .flatten()
            .filter_map(Value::as_str)
            .map(str::to_string)
            .collect();
        for entry in &mut entries {
            if let Some(object) = entry.as_object_mut() {
                ensure_wireguard_credentials(object, settings, &used);
                if let Some(values) = object.get("allowedIPs").and_then(Value::as_array) {
                    used.extend(values.iter().filter_map(Value::as_str).map(str::to_string));
                }
            }
        }
    }
    let existing = db::clients::list_by_inbound(&state.db, inbound_id).await?;
    if entries.is_empty() {
        if replace {
            db::client_inbounds::detach_inbound(&state.db, inbound_id).await?;
            db::client_inbounds::delete_orphans(&state.db).await?;
        }
        return Ok(());
    }

    let method = settings
        .get("method")
        .and_then(Value::as_str)
        .unwrap_or("2022-blake3-aes-128-gcm");
    let mut seen = std::collections::HashSet::new();

    for entry in entries {
        let Some(object) = entry.as_object() else {
            continue;
        };
        let email = object
            .get("email")
            .and_then(Value::as_str)
            .map(str::trim)
            .filter(|value| !value.is_empty())
            .map(str::to_string)
            .or_else(|| {
                object
                    .get("user")
                    .and_then(Value::as_str)
                    .filter(|value| !value.is_empty())
                    .map(str::to_string)
            })
            .unwrap_or_else(|| format!("user-{inbound_id}-{}", random_alnum(6)));
        if !seen.insert(email.clone()) {
            continue;
        }
        let mut client_settings = match protocol {
            "vless" | "vmess" => {
                let id = object
                    .get("id")
                    .and_then(Value::as_str)
                    .filter(|value| !value.is_empty())
                    .map(str::to_string)
                    .unwrap_or_else(|| uuid::Uuid::new_v4().to_string());
                if protocol == "vmess" {
                    json!({
                        "id": id,
                        "alterId": object.get("alterId").cloned().unwrap_or(json!(0)),
                        "security": object.get("security").cloned().unwrap_or(json!("auto")),
                    })
                } else {
                    json!({
                        "id": id,
                        "flow": object.get("flow").cloned().unwrap_or(json!("")),
                    })
                }
            }
            "trojan" => json!({
                "password": object
                    .get("password")
                    .and_then(Value::as_str)
                    .filter(|value| !value.is_empty())
                    .map(str::to_string)
                    .unwrap_or_else(|| random_alnum(20)),
            }),
            "shadowsocks" => {
                let password = object
                    .get("password")
                    .and_then(Value::as_str)
                    .filter(|value| !value.is_empty())
                    .map(str::to_string)
                    .unwrap_or_else(|| {
                        let bytes = if method.contains("256") { 32 } else { 16 };
                        random_b64(bytes)
                    });
                json!({ "password": password })
            }
            "http" | "mixed" => json!({
                "user": object
                    .get("user")
                    .and_then(Value::as_str)
                    .filter(|value| !value.is_empty())
                    .map(str::to_string)
                    .unwrap_or_else(|| email.clone()),
                "pass": object
                    .get("pass")
                    .and_then(Value::as_str)
                    .filter(|value| !value.is_empty())
                    .map(str::to_string)
                    .unwrap_or_else(|| random_alnum(16)),
            }),
            "hysteria" => json!({
                "auth": object
                    .get("auth")
                    .and_then(Value::as_str)
                    .filter(|value| !value.is_empty())
                    .map(str::to_string)
                    .unwrap_or_else(|| random_alnum(16)),
            }),
            "wireguard" => json!({
                "privateKey": object.get("privateKey").and_then(Value::as_str).unwrap_or_default(),
                "publicKey": object.get("publicKey").and_then(Value::as_str).unwrap_or_default(),
                "preSharedKey": object.get("preSharedKey").and_then(Value::as_str).unwrap_or_default(),
                "allowedIPs": object.get("allowedIPs").cloned().unwrap_or(json!([])),
                "keepAlive": object.get("keepAlive").cloned().unwrap_or(json!(0)),
            }),
            "masque" => json!({
                "password": object
                    .get("password")
                    .and_then(Value::as_str)
                    .filter(|value| !value.is_empty())
                    .map(str::to_string)
                    .unwrap_or_else(|| random_alnum(16)),
            }),
            _ => json!({}),
        };
        // 3x-ui exports each client's subId alongside its credentials; clients
        // created through the native panel get one on demand so QR/subLinks
        // work for every inbound import path.
        if let (Some(sub_id), Some(map)) = (
            object
                .get("subId")
                .and_then(Value::as_str)
                .filter(|value| !value.is_empty()),
            client_settings.as_object_mut(),
        ) {
            map.entry("subId".to_string())
                .or_insert_with(|| json!(sub_id));
        }
        ensure_sub_id(&mut client_settings);

        let existing_client = db::clients::find_by_email(&state.db, &email).await?;
        if let Some(client) = existing_client {
            let mut merged = client.settings.0.as_object().cloned().unwrap_or_default();
            if let Some(values) = client_settings.as_object() {
                for (key, value) in values {
                    merged.insert(key.clone(), value.clone());
                }
            }
            let input = db::clients::ClientInput {
                inbound_id: client.inbound_id,
                email: email.clone(),
                enable: object
                    .get("enable")
                    .and_then(Value::as_bool)
                    .unwrap_or(client.enable),
                total: object
                    .get("totalGB")
                    .and_then(Value::as_i64)
                    .unwrap_or(client.total),
                expiry_time: object
                    .get("expiryTime")
                    .and_then(Value::as_i64)
                    .unwrap_or(client.expiry_time),
                settings: Value::Object(merged),
                comment: object
                    .get("comment")
                    .and_then(Value::as_str)
                    .unwrap_or(&client.comment)
                    .to_string(),
                group_name: client.group_name.clone(),
                limit_ip: object
                    .get("limitIp")
                    .and_then(Value::as_i64)
                    .unwrap_or(client.limit_ip),
                limit_hwid: object
                    .get("limitHwid")
                    .and_then(Value::as_i64)
                    .unwrap_or(client.limit_hwid),
                reset_days: object
                    .get("reset")
                    .and_then(Value::as_i64)
                    .unwrap_or(client.reset_days),
            };
            db::clients::update(&state.db, client.id, &input).await?;
            db::client_inbounds::attach(&state.db, client.id, inbound_id).await?;
        } else {
            let input = db::clients::ClientInput {
                inbound_id,
                email,
                enable: object
                    .get("enable")
                    .and_then(Value::as_bool)
                    .unwrap_or(true),
                total: object.get("totalGB").and_then(Value::as_i64).unwrap_or(0),
                expiry_time: object
                    .get("expiryTime")
                    .and_then(Value::as_i64)
                    .unwrap_or(0),
                settings: client_settings,
                comment: object
                    .get("comment")
                    .and_then(Value::as_str)
                    .unwrap_or_default()
                    .to_string(),
                group_name: String::new(),
                limit_ip: object.get("limitIp").and_then(Value::as_i64).unwrap_or(0),
                limit_hwid: object.get("limitHwid").and_then(Value::as_i64).unwrap_or(0),
                reset_days: object.get("reset").and_then(Value::as_i64).unwrap_or(0),
            };
            let client_id = db::clients::create(&state.db, &input).await?;
            db::client_inbounds::attach(&state.db, client_id, inbound_id).await?;
        }
    }

    if replace {
        for client in existing {
            if !seen.contains(&client.email) {
                db::client_inbounds::detach(&state.db, client.id, inbound_id).await?;
            }
        }
        db::client_inbounds::delete_orphans(&state.db).await?;
    }
    Ok(())
}

// 3x-ui's add/bulkCreate posts {"client": {...}, "inboundIds": [...]}; read_params
// stringifies the nested object, so fold its fields back into the flat map.

pub async fn inbounds_all_links(
    State(state): State<AppState>,
    headers: HeaderMap,
) -> AppResult<Json<Value>> {
    let public = crate::api::inbounds::public_address(&state, &headers).await?;
    let mut links = Vec::new();
    for inbound in db::inbounds::list(&state.db).await? {
        // Same precedence as the frontend link builder: custom address, then
        // the listen address, then the panel's public host.
        let address = match inbound.share_addr_strategy.as_str() {
            "custom" if !inbound.share_addr.trim().is_empty() => inbound.share_addr.trim(),
            "listen" if !inbound.listen.is_empty() => inbound.listen.trim(),
            _ => public.as_str(),
        };
        let clients = db::clients::list_by_inbound(&state.db, inbound.id).await?;
        for client in &clients {
            if let Ok(Some(link)) = client_link(&inbound, client, address) {
                links.push(Value::String(link));
            }
        }
    }
    Ok(ok(Value::Array(links)))
}

pub async fn inbound_fallbacks_get(
    State(state): State<AppState>,
    Path(id): Path<i64>,
) -> AppResult<Json<Value>> {
    let Some(inbound) = db::inbounds::get(&state.db, id).await? else {
        return Ok(fail("入站不存在"));
    };
    let fallbacks = inbound
        .settings
        .0
        .get("fallbacks")
        .and_then(Value::as_array)
        .cloned()
        .unwrap_or_default();
    let items = fallbacks
        .into_iter()
        .map(|item| {
            json!({
                "childId": 0,
                "name": item.get("name").cloned().unwrap_or(json!("")),
                "alpn": item.get("alpn").cloned().unwrap_or(json!("")),
                "path": item.get("path").cloned().unwrap_or(json!("")),
                "dest": item.get("dest").cloned().unwrap_or(json!("")),
                "xver": item.get("xver").cloned().unwrap_or(json!(0)),
            })
        })
        .collect::<Vec<_>>();
    Ok(ok(Value::Array(items)))
}

pub async fn inbound_fallbacks_put(
    State(state): State<AppState>,
    Path(id): Path<i64>,
    req: Request,
) -> AppResult<Json<Value>> {
    let params = read_params(req).await?;
    let Some(raw) = params.get("fallbacks") else {
        return Ok(fail("缺少 fallbacks 参数"));
    };
    let parsed: Value = match serde_json::from_str(raw) {
        Ok(value) => value,
        Err(err) => return Ok(fail(format!("fallbacks JSON 无效：{err}"))),
    };
    let Some(rows) = parsed.as_array() else {
        return Ok(fail("fallbacks 必须为数组"));
    };
    let fallbacks = rows
        .iter()
        .filter(|row| {
            row.get("dest")
                .and_then(Value::as_str)
                .is_some_and(|dest| !dest.trim().is_empty())
                || row
                    .get("childId")
                    .and_then(Value::as_i64)
                    .is_some_and(|id| id > 0)
        })
        .map(|row| {
            json!({
                "name": row.get("name").and_then(Value::as_str).unwrap_or_default(),
                "alpn": row.get("alpn").and_then(Value::as_str).unwrap_or_default(),
                "path": row.get("path").and_then(Value::as_str).unwrap_or_default(),
                "dest": row.get("dest").and_then(Value::as_str).unwrap_or_default(),
                "xver": row.get("xver").and_then(Value::as_i64).unwrap_or(0),
            })
        })
        .collect::<Vec<_>>();
    let Some(inbound) = db::inbounds::get(&state.db, id).await? else {
        return Ok(fail("入站不存在"));
    };
    let mut settings = inbound.settings.0.clone();
    if let Some(object) = settings.as_object_mut() {
        object.insert("fallbacks".into(), Value::Array(fallbacks));
    }
    db::inbounds::set_settings(&state.db, id, &settings).await?;
    if let Err(err) = service::apply(&state).await {
        return Ok(fail(format!("fallbacks 已保存，但应用配置失败：{err}")));
    }
    Ok(ok_msg("已保存回落配置", Value::Null))
}

pub async fn inbound_reset_traffic(
    State(state): State<AppState>,
    Path(id): Path<i64>,
) -> AppResult<Json<Value>> {
    if db::inbounds::get(&state.db, id).await?.is_none() {
        return Ok(fail("入站不存在"));
    }
    // A client's stored total aggregates every inbound it is attached to, so
    // an inbound reset clears the whole total (3x-ui does the same); the
    // baselines stay and only new bytes are billed afterwards.
    for client in db::clients::list_by_inbound(&state.db, id).await? {
        db::clients::reset_traffic(&state.db, client.id).await?;
    }
    db::inbounds::reset_traffic(&state.db, id).await?;
    Ok(ok_msg("已重置入站及关联客户端流量", Value::Null))
}

pub async fn inbound_del_all_clients(
    State(state): State<AppState>,
    Path(id): Path<i64>,
) -> AppResult<Json<Value>> {
    let deleted = db::clients::delete_by_inbound(&state.db, id).await?;
    db::client_inbounds::delete_orphans(&state.db).await?;
    if deleted > 0 {
        let _ = service::apply(&state).await;
    }
    Ok(ok_msg(
        format!("已删除 {deleted} 个客户端"),
        json!({ "deleted": deleted }),
    ))
}

pub async fn inbounds_bulk_del(
    State(state): State<AppState>,
    req: Request,
) -> AppResult<Json<Value>> {
    let params = read_params(req).await?;
    let ids = json_i64_list(&params, "ids");
    let mut deleted = 0;
    for id in ids {
        if db::inbounds::delete(&state.db, id).await? {
            deleted += 1;
        }
    }
    db::client_inbounds::delete_orphans(&state.db).await?;
    if deleted > 0 {
        let _ = service::apply(&state).await;
    }
    Ok(ok_msg(
        format!("已删除 {deleted} 个入站"),
        json!({ "deleted": deleted }),
    ))
}

pub async fn inbounds_reset_all_traffic(State(state): State<AppState>) -> AppResult<Json<Value>> {
    for inbound in db::inbounds::list(&state.db).await? {
        db::inbounds::reset_traffic(&state.db, inbound.id).await?;
    }
    for client in db::clients::list_all(&state.db).await? {
        db::clients::reset_traffic(&state.db, client.id).await?;
    }
    Ok(ok_msg("已重置全部入站与客户端流量", Value::Null))
}
