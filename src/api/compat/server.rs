use std::collections::HashSet;

use axum::{
    extract::{Path, Request, State},
    Json,
};
use serde_json::{json, Value};

use super::{coerce_form_value, fail, ok, read_params, stored_settings, template_string};
use crate::{
    api::{logs, public_ip},
    auth::{self, SESSION_TTL},
    db::{self, models::now},
    error::AppResult,
    service,
    state::AppState,
    sys,
};
pub async fn setting_all(State(state): State<AppState>) -> AppResult<Json<Value>> {
    let values = db::settings::get_all(&state.db).await?;
    let mut object = stored_settings(&values);
    let traffic_poll_secs = values
        .get("traffic_poll_secs")
        .and_then(|value| value.parse::<i64>().ok())
        .unwrap_or(5);
    let template = template_string(&state).await;
    // Seed the new setting from the legacy native public_address row so
    // upgrades keep using the address the admin already configured.
    let legacy_public_address = values.get("public_address").cloned().unwrap_or_default();
    let seeded_node_address = object
        .get("nodeAddress")
        .and_then(Value::as_str)
        .map(str::trim)
        .map(str::to_string)
        .or_else(|| {
            object
                .get("webDomain")
                .and_then(Value::as_str)
                .map(str::trim)
                .filter(|value| !value.is_empty())
                .map(str::to_string)
        })
        .unwrap_or(legacy_public_address);
    let defaults = json!({
        "webListen": state.cfg.listen.ip().to_string(),
        "webPort": state.cfg.listen.port() as i64,
        "webDomain": "",
        "nodeAddress": seeded_node_address,
        "webBasePath": state.base_path(),
        "webCertFile": "",
        "webKeyFile": "",
        "xrayBin": state.cfg.xray_bin.to_string_lossy(),
        "xrayConfig": state.cfg.xray_config.to_string_lossy(),
        "xrayApiAddr": state.cfg.xray_api_addr,
        "xrayLogFile": state
            .cfg
            .xray_log_file
            .as_deref()
            .map(|path| path.to_string_lossy().into_owned())
            .unwrap_or_default(),
        "secureCookie": state.cfg.secure_cookie,
        "sessionMaxAge": SESSION_TTL / 60,
        "pageSize": 25,
        "expireDiff": 0,
        "trafficDiff": 0,
        "xrayTemplateConfig": template,
        "tgBotEnable": false,
        "discordEnabled": false,
        "remarkTemplate": "{{INBOUND}}-{{EMAIL}}",
        "loginNotifyWebhook": "",
        "updateProxy": "",
        "outboundCheckEnabled": false,
        "outboundCheckTags": "",
        "outboundCheckIntervalMinutes": 5,
        "ipDataCloudKey": "",
    });
    if let Some(defaults) = defaults.as_object() {
        for (key, value) in defaults {
            object.entry(key.clone()).or_insert_with(|| value.clone());
        }
    }
    // Saved values must win: overwriting them here made the settings page
    // snap back to the running config and look like the save never happened.
    object.insert("xrayTemplateConfig".into(), json!(template));
    // The live prefix is authoritative even if an old row predates validation.
    object.insert("webBasePath".into(), json!(state.base_path()));
    // The poll interval lives in its own settings row because the traffic job
    // reads it directly; keep the UI value in sync with it.
    object.insert("trafficPollSecs".into(), json!(traffic_poll_secs));
    Ok(ok(Value::Object(object)))
}

pub async fn setting_update(State(state): State<AppState>, req: Request) -> AppResult<Json<Value>> {
    let mut params = read_params(req).await?;
    let mut base_path_update = None;
    let mut outbound_check_changed = false;
    for key in [
        crate::outbound_check::ENABLED_KEY,
        crate::outbound_check::TAGS_KEY,
        crate::outbound_check::INTERVAL_KEY,
    ] {
        if params.contains_key(key) {
            outbound_check_changed = true;
        }
    }
    if let Some(raw) = params.get("webBasePath") {
        match crate::web::base_path::normalize(raw) {
            Some(path) => {
                params.insert("webBasePath".into(), path.clone());
                base_path_update = Some(path);
            }
            None => return Ok(fail("面板路径格式必须类似 /secret/")),
        }
    }
    if let Some(port) = params.get("webPort") {
        match port.trim().parse::<u16>() {
            Ok(value) if value > 0 => {}
            _ => return Ok(fail("面板端口必须为 1-65535")),
        }
    }
    if let Some(listen) = params.get("webListen") {
        let listen = listen.trim();
        if !listen.is_empty() && listen.parse::<std::net::IpAddr>().is_err() {
            return Ok(fail("监听地址必须为 IP 地址或留空"));
        }
    }
    if let Some(url) = params.get("loginNotifyWebhook") {
        let url = url.trim();
        if !url.is_empty() && !(url.starts_with("http://") || url.starts_with("https://")) {
            return Ok(fail("微信 Webhook 必须以 http:// 或 https:// 开头"));
        }
    }
    if let Some(raw) = params.get("ipDataCloudKey") {
        let key = raw.trim();
        if key.chars().any(char::is_whitespace) || key.len() > 256 {
            return Ok(fail("IP数据云 API Key 格式无效"));
        }
        params.insert("ipDataCloudKey".into(), key.to_string());
    }
    if let Some(url) = params.get("updateProxy") {
        if let Err(err) = crate::outbound_subs::validate_proxy(url) {
            return Ok(fail(format!("更新代理设置无效：{err}")));
        }
    }
    if let Some(raw) = params.get("nodeAddress").cloned() {
        let address = raw.trim();
        let bracketed_v6 = address.starts_with('[') && address.ends_with(']');
        if address.contains("://")
            || address.contains('/')
            || address.chars().any(char::is_whitespace)
            || (address.matches(':').count() == 1 && !bracketed_v6)
            || address.contains("]:")
        {
            return Ok(fail("节点地址必须为不含协议、端口、路径和空格的主机名"));
        }
        params.insert("nodeAddress".into(), address.to_string());
    }
    if let Some(raw) = params.get("trafficPollSecs") {
        match raw.trim().parse::<u64>() {
            Ok(value) if (2..=300).contains(&value) => {
                db::settings::set(&state.db, "traffic_poll_secs", &value.to_string()).await?;
                state.refresh_notify.notify_one();
            }
            _ => return Ok(fail("trafficPollSecs 必须为 2-300")),
        }
    }
    if let Some(raw) = params.get(crate::outbound_check::INTERVAL_KEY) {
        match raw.trim().parse::<i64>() {
            Ok(value) if (1..=1440).contains(&value) => {}
            _ => return Ok(fail("出站检测频率必须为 1-1440 分钟")),
        }
    }
    if let Some(raw) = params.get(crate::outbound_check::TAGS_KEY) {
        let mut tags: Vec<String> = Vec::new();
        for tag in raw.split(',') {
            let tag = tag.trim();
            if !tag.is_empty() && !tags.iter().any(|known| known == tag) {
                tags.push(tag.to_string());
            }
        }
        params.insert(crate::outbound_check::TAGS_KEY.into(), tags.join(","));
    }
    let mut object = stored_settings(&db::settings::get_all(&state.db).await?);

    // Saving panel settings never restarts anything. The Xray page has its
    // own save endpoint; here we only persist values that take effect on the
    // next "restart panel" click or on the next background tick.
    for (key, value) in params {
        if key == "xrayTemplateConfig" {
            continue;
        }
        // Keep the API key a string even when it is all digits.
        let stored = if key == "ipDataCloudKey" {
            json!(value)
        } else {
            coerce_form_value(&value)
        };
        object.insert(key, stored);
    }
    let serialized = serde_json::to_string(&Value::Object(object)).unwrap_or_else(|_| "{}".into());
    db::settings::set(&state.db, "x3ui_settings", &serialized).await?;
    // The traffic loop caches the poll interval and enforcement flags between
    // ticks; wake it so a save applies immediately instead of after the next
    // natural refresh.
    state.refresh_notify.notify_one();
    tracing::info!(
        outbound_check = outbound_check_changed,
        "panel settings saved"
    );
    if outbound_check_changed {
        state.outbound_check_notify.notify_one();
    }
    if let Some(path) = base_path_update {
        state.set_base_path(path);
    }
    Ok(ok(Value::Null))
}

pub async fn setting_defaults(State(state): State<AppState>) -> AppResult<Json<Value>> {
    let values = db::settings::get_all(&state.db).await?;
    let stored = stored_settings(&values);
    let traffic_poll_secs = values
        .get("traffic_poll_secs")
        .and_then(|value| value.parse::<i64>().ok())
        .unwrap_or(5);
    // The clients page reads pageSize/expireDiff/trafficDiff from this endpoint;
    // omitting pageSize made it fall back to its "one long page" mode.
    let value_or = |key: &str, fallback: Value| {
        stored
            .get(key)
            .filter(|value| !value.is_null())
            .cloned()
            .unwrap_or(fallback)
    };
    // nodeAddress is the canonical share/QR host. webDomain stays in the
    // payload for older code paths that still read it.
    let node_address = stored
        .get("nodeAddress")
        .and_then(Value::as_str)
        .or_else(|| stored.get("webDomain").and_then(Value::as_str))
        .map(str::trim)
        .filter(|value| !value.is_empty())
        .unwrap_or_default()
        .to_string();
    Ok(ok(json!({
        "pageSize": value_or("pageSize", json!(25)),
        "sessionMaxAge": value_or("sessionMaxAge", json!(SESSION_TTL / 60)),
        "datepicker": value_or("datepicker", json!("gregorian")),
        "timeLocation": value_or("timeLocation", json!("")),
        "restartXrayOnClientDisable": value_or("restartXrayOnClientDisable", json!(true)),
        "trafficPollSecs": traffic_poll_secs,
        "expireDiff": value_or("expireDiff", json!(0)),
        "trafficDiff": value_or("trafficDiff", json!(0)),
        "tgBotEnable": value_or("tgBotEnable", json!(false)),
        "ipLimitEnable": value_or("ipLimitEnable", json!(false)),
        "webDomain": node_address.clone(),
        "nodeAddress": node_address,
    })))
}

pub async fn factory_defaults() -> Json<Value> {
    // Values are strings; the settings page compares them against the current
    // form value to decide whether to show its "default" tag.
    ok(json!({
        "webListen": "0.0.0.0",
        "webPort": "2053",
        "webBasePath": "/",
        "nodeAddress": "",
        "sessionMaxAge": (SESSION_TTL / 60).to_string(),
        "pageSize": "25",
        "restartXrayOnClientDisable": "true",
        "loginNotifyWebhook": "",
        "updateProxy": "",
        "xrayBin": "/usr/local/bin/xray",
        "xrayConfig": "/usr/local/etc/xray/config.json",
        "xrayApiAddr": "127.0.0.1:10085",
        "xrayLogFile": "",
        "secureCookie": "false",
        "datepicker": "gregorian",
    }))
}

pub async fn default_json_config() -> AppResult<Json<Value>> {
    Ok(ok(crate::xray::config::default_extra()))
}

pub async fn server_status(State(state): State<AppState>) -> AppResult<Json<Value>> {
    let system = sys::snapshot();
    let xray = state.xray.status().await;
    let cores = std::thread::available_parallelism()
        .map(|n| n.get())
        .unwrap_or(1);
    let state_name = if xray.running { "running" } else { "stop" };
    let color = if xray.running { "green" } else { "orange" };
    let public_ip = public_ip::public_ip_json().await;
    Ok(ok(json!({
        "cpu": system.cpu_percent,
        "cpuCores": cores,
        "logicalPro": cores,
        "cpuSpeedMhz": system.cpu_speed_mhz,
        "loads": [system.load1, system.load5, system.load15],
        "mem": { "current": system.mem_used, "total": system.mem_total },
        "swap": { "current": system.swap_used, "total": system.swap_total },
        "disk": { "current": system.disk_used, "total": system.disk_total },
        "netIO": {
            "up": system.net_tx_rate.round() as u64,
            "down": system.net_rx_rate.round() as u64,
        },
        "netTraffic": { "sent": system.net_tx_bytes, "recv": system.net_rx_bytes },
        "tcpCount": system.tcp_count,
        "udpCount": system.udp_count,
        "publicIP": public_ip,
        "uptime": system.uptime,
        "appUptime": now() - state.started_at,
        "appStats": {
            "threads": system.threads,
            "mem": system.process_rss,
            "uptime": now() - state.started_at,
        },
        "xray": {
            "state": state_name,
            "errorMsg": xray.last_error.unwrap_or_default(),
            "version": xray.version.unwrap_or_default(),
            "color": color,
        }
    })))
}

pub async fn server_logs(
    State(state): State<AppState>,
    Path(rows): Path<String>,
    req: Request,
) -> Json<Value> {
    let params = read_params(req).await.unwrap_or_default();
    let limit = rows.parse::<usize>().unwrap_or(20).clamp(1, 5000);
    // The log viewer asks for one origin at a time. Without `source` this
    // endpoint keeps its historical meaning: the captured Xray process log.
    match params.get("source").map(String::as_str) {
        Some("panel") => {
            if let Some(name) = params
                .get("file")
                .map(String::as_str)
                .filter(|value| !value.is_empty())
            {
                let Some(path) = crate::panel_log::resolve_log_file(&state.cfg.panel_log_dir, name)
                else {
                    return fail("日志文件名无效");
                };
                return match logs::tail_lines(&path, limit).await {
                    Some(lines) => ok(Value::Array(lines.into_iter().map(Value::String).collect())),
                    None => fail("日志文件不存在或无法读取"),
                };
            }
            return ok(Value::Array(
                logs::panel_lines(&state, limit)
                    .into_iter()
                    .map(Value::String)
                    .collect(),
            ));
        }
        Some("xray") => {
            if let Some(history) = params
                .get("history")
                .map(String::as_str)
                .filter(|value| !value.is_empty())
            {
                let Some(path) = crate::panel_log::resolve_log_file_with_prefix(
                    &state.cfg.panel_log_dir,
                    history,
                    crate::xray::XRAY_LOG_PREFIX,
                ) else {
                    return fail("日志文件名无效");
                };
                return match logs::tail_lines(&path, limit).await {
                    Some(lines) => ok(json!({
                        "kind": "error",
                        "configured": true,
                        "path": path.display().to_string(),
                        "exists": true,
                        "fallback": false,
                        "lines": lines,
                    })),
                    None => fail("日志文件不存在或无法读取"),
                };
            }
            let file = params.get("file").map(String::as_str).unwrap_or("error");
            return ok(logs::xray_payload(&state, file, limit).await);
        }
        _ => {}
    }
    let active_xray_log = state.cfg.active_xray_log_path();
    if let Some(lines) = logs::tail_lines(&active_xray_log, limit).await {
        if !lines.is_empty() {
            return ok(Value::Array(lines.into_iter().map(Value::String).collect()));
        }
    }
    let buffer = state.xray_logs.lock().await;
    let skip = buffer.len().saturating_sub(limit);
    ok(Value::Array(
        buffer
            .iter()
            .skip(skip)
            .map(|entry| Value::String(entry.line.clone()))
            .collect(),
    ))
}

pub async fn server_panel_log_files(State(state): State<AppState>) -> Json<Value> {
    ok(json!(crate::panel_log::list_log_files(
        &state.cfg.panel_log_dir
    )))
}

pub async fn server_xray_log_files(State(state): State<AppState>) -> Json<Value> {
    ok(json!(crate::panel_log::list_log_files_with_prefix(
        &state.cfg.panel_log_dir,
        crate::xray::XRAY_LOG_PREFIX,
    )))
}

pub async fn server_restart_xray(State(state): State<AppState>) -> Json<Value> {
    tracing::info!("xray restart requested from dashboard");
    match service::restart_xray(&state).await {
        Ok(()) => ok(Value::Null),
        Err(err) => fail(format!("重启 Xray 失败：{err}")),
    }
}

pub async fn server_stop_xray(State(state): State<AppState>) -> Json<Value> {
    tracing::info!("xray stop requested from dashboard");
    state.xray.stop().await;
    ok(Value::Null)
}

pub async fn setting_update_user(
    State(state): State<AppState>,
    req: Request,
) -> AppResult<Json<Value>> {
    let params = read_params(req).await?;
    let old_username = params.get("oldUsername").cloned().unwrap_or_default();
    let old_password = params.get("oldPassword").cloned().unwrap_or_default();
    let new_username = params
        .get("newUsername")
        .map(|value| value.trim().to_string())
        .unwrap_or_default();
    let new_password = params.get("newPassword").cloned().unwrap_or_default();
    let user = match db::users::find_by_username(&state.db, old_username.trim()).await? {
        Some(user) => user,
        None => return Ok(fail("用户名或密码错误")),
    };
    if !auth::verify_password(&old_password, &user.password_hash) {
        return Ok(fail("用户名或密码错误"));
    }
    let username = if new_username.is_empty() {
        user.username.clone()
    } else {
        new_username
    };
    if new_password.is_empty() && username == user.username {
        return Ok(fail("没有需要更新的内容"));
    }
    if username != user.username
        && db::users::find_by_username(&state.db, &username)
            .await?
            .is_some()
    {
        return Ok(fail("用户名已存在"));
    }
    let password_hash = if new_password.is_empty() {
        user.password_hash.clone()
    } else {
        match auth::hash_password(&new_password) {
            Ok(hash) => hash,
            Err(err) => return Ok(fail(format!("生成密码哈希失败：{err}"))),
        }
    };
    db::users::update(&state.db, user.id, &username, &password_hash).await?;
    db::sessions::delete_for_user(&state.db, user.id).await?;
    Ok(ok(Value::Null))
}

pub async fn setting_restart_panel() -> Json<Value> {
    tracing::info!("panel restart requested");
    tokio::spawn(async {
        tokio::time::sleep(std::time::Duration::from_millis(400)).await;
        std::process::exit(1);
    });
    ok(Value::Null)
}

pub async fn server_config_json(State(state): State<AppState>) -> AppResult<Json<Value>> {
    let config = service::config_value(&state)
        .await
        .map_err(crate::error::AppError::Internal)?;
    Ok(ok(config))
}

pub async fn server_xray_versions(State(state): State<AppState>) -> Json<Value> {
    match crate::updates::xray_versions(&state).await {
        Ok(versions) => ok(json!(versions)),
        Err(err) => fail(format!("获取 Xray 版本失败：{err:#}")),
    }
}

pub async fn server_install_xray(
    State(state): State<AppState>,
    Path(version): Path<String>,
) -> Json<Value> {
    if version.trim().is_empty() {
        return fail("缺少 Xray 版本参数");
    }
    match crate::updates::install_xray(&state, version.trim()).await {
        Ok(()) => ok(Value::Null),
        Err(err) => fail(format!("安装 Xray {version} 失败：{err:#}")),
    }
}

pub async fn panel_update_check(State(state): State<AppState>) -> Json<Value> {
    match crate::panel_update::check(&state).await {
        Ok(info) => ok(info),
        Err(err) => fail(format!("检查面板更新失败：{err:#}")),
    }
}

pub async fn panel_update_run(State(state): State<AppState>) -> Json<Value> {
    match crate::panel_update::install(&state).await {
        Ok(info) => ok(info),
        Err(err) => fail(format!("更新面板失败：{err:#}")),
    }
}

pub async fn server_update_geofile_all(State(state): State<AppState>) -> Json<Value> {
    match crate::updates::update_geofile(&state, None).await {
        Ok(count) => ok(json!({ "installed": count })),
        Err(err) => fail(format!("更新 Geofiles 失败：{err:#}")),
    }
}

pub async fn server_update_geofile_one(
    State(state): State<AppState>,
    Path(file): Path<String>,
) -> Json<Value> {
    match crate::updates::update_geofile(&state, Some(file.trim())).await {
        Ok(count) => ok(json!({ "installed": count })),
        Err(err) => fail(format!("更新 Geofile 失败：{err:#}")),
    }
}

pub async fn server_new_uuid() -> Json<Value> {
    ok(json!(uuid::Uuid::new_v4().to_string()))
}

pub async fn server_new_x25519(State(state): State<AppState>) -> Json<Value> {
    let output = tokio::time::timeout(
        std::time::Duration::from_secs(8),
        tokio::process::Command::new(&state.cfg.xray_bin)
            .arg("x25519")
            .output(),
    )
    .await;
    let output = match output {
        Ok(Ok(output)) if output.status.success() => output,
        _ => return fail("Xray x25519 生成失败"),
    };
    let text = String::from_utf8_lossy(&output.stdout);
    let private = text
        .lines()
        .find(|line| line.to_ascii_lowercase().contains("private"))
        .and_then(|line| {
            line.split_once(':')
                .map(|(_, value)| value.trim().to_string())
        });
    let public = text
        .lines()
        .find(|line| line.to_ascii_lowercase().contains("public"))
        .and_then(|line| {
            line.split_once(':')
                .map(|(_, value)| value.trim().to_string())
        });
    match (private, public) {
        (Some(private_key), Some(public_key)) => {
            ok(json!({ "privateKey": private_key, "publicKey": public_key }))
        }
        _ => fail("无法解析 Xray x25519 输出"),
    }
}

pub async fn server_new_vless_enc(State(state): State<AppState>) -> Json<Value> {
    let output = tokio::time::timeout(
        std::time::Duration::from_secs(8),
        tokio::process::Command::new(&state.cfg.xray_bin)
            .arg("vlessenc")
            .output(),
    )
    .await;
    let output = match output {
        Ok(Ok(output)) if output.status.success() => output,
        _ => return fail("Xray vlessenc 执行失败（版本过低或文件缺失）"),
    };
    let text = String::from_utf8_lossy(&output.stdout);
    ok(json!({ "auths": vless_enc_auths(&text) }))
}

// `xray vlessenc` prints an "Authentication: <label>" line followed by a
// {decryption, encryption} block, one pair per auth kind.
pub(super) fn vless_enc_auths(text: &str) -> Vec<Value> {
    let mut auths = Vec::new();
    let mut label: Option<String> = None;
    let mut body = String::new();
    let push_block = |label: &str, body: &str, auths: &mut Vec<Value>| {
        let (Some(decryption), Some(encryption)) = (
            json_string_field(body, "decryption"),
            json_string_field(body, "encryption"),
        ) else {
            return;
        };
        let normalized: String = label
            .chars()
            .filter(|c| c.is_ascii_alphanumeric())
            .collect::<String>()
            .to_ascii_lowercase();
        let base_id = if normalized.contains("mlkem768") {
            "mlkem768"
        } else if normalized.contains("x25519") {
            "x25519"
        } else {
            return;
        };
        for (suffix, mode, mode_label) in [
            ("", "native", ""),
            ("_xorpub", "xorpub", " (xorpub)"),
            ("_random", "random", " (random)"),
        ] {
            auths.push(json!({
                "id": format!("{base_id}{suffix}"),
                "label": format!("{label}{mode_label}"),
                "decryption": decryption.replacen(".native.", &format!(".{mode}."), 1),
                "encryption": encryption.replacen(".native.", &format!(".{mode}."), 1),
            }));
        }
    };
    for line in text.lines() {
        let trimmed = line.trim();
        if let Some(rest) = trimmed.strip_prefix("Authentication:") {
            if let Some(previous) = label.take() {
                push_block(&previous, &body, &mut auths);
            }
            body.clear();
            label = Some(rest.trim().to_string());
        } else if label.is_some() {
            body.push_str(line);
            body.push('\n');
        }
    }
    if let Some(previous) = label {
        push_block(&previous, &body, &mut auths);
    }
    auths
}

fn json_string_field(body: &str, field: &str) -> Option<String> {
    let start = body.find(&format!("\"{field}\""))?;
    let rest = &body[start..];
    let rest = &rest[rest.find(':')? + 1..];
    let rest = &rest[rest.find('"')? + 1..];
    Some(rest[..rest.find('"')?].to_string())
}

async fn run_xray_generator(state: &AppState, args: &[&str]) -> Result<String, String> {
    let output = tokio::time::timeout(
        std::time::Duration::from_secs(10),
        tokio::process::Command::new(&state.cfg.xray_bin)
            .args(args)
            .output(),
    )
    .await
    .map_err(|_| "Xray 命令执行超时".to_string())?
    .map_err(|err| format!("运行 Xray {} 失败：{err}", args.join(" ")))?;
    if !output.status.success() {
        return Err(format!(
            "Xray {} 执行失败：{}",
            args.join(" "),
            String::from_utf8_lossy(&output.stderr).trim()
        ));
    }
    Ok(String::from_utf8_lossy(&output.stdout).into_owned())
}

// Both `xray mldsa65` and `xray mlkem768` print two labelled "Label: value"
// lines (Seed plus the public half).
fn parse_key_pair_output(text: &str) -> Option<(String, String)> {
    let mut values = text.lines().filter_map(|line| {
        line.split_once(':')
            .map(|(_, value)| value.trim())
            .filter(|value| !value.is_empty())
    });
    Some((values.next()?.to_string(), values.next()?.to_string()))
}

pub async fn server_new_mldsa65(State(state): State<AppState>) -> Json<Value> {
    match run_xray_generator(&state, &["mldsa65"]).await {
        Ok(text) => match parse_key_pair_output(&text) {
            Some((seed, verify)) => ok(json!({ "seed": seed, "verify": verify })),
            None => fail("无法解析 Xray ML-DSA-65 输出"),
        },
        Err(err) => fail(err),
    }
}

pub async fn server_new_mlkem768(State(state): State<AppState>) -> Json<Value> {
    match run_xray_generator(&state, &["mlkem768"]).await {
        Ok(text) => match parse_key_pair_output(&text) {
            Some((seed, client)) => ok(json!({ "seed": seed, "client": client })),
            None => fail("无法解析 Xray ML-KEM-768 输出"),
        },
        Err(err) => fail(err),
    }
}

pub async fn server_new_ech_cert(State(state): State<AppState>, req: Request) -> Json<Value> {
    let params = match read_params(req).await {
        Ok(params) => params,
        Err(err) => return fail(err.to_string()),
    };
    let sni = params.get("sni").map(|value| value.trim()).unwrap_or("");
    if sni.is_empty() {
        return fail("生成 ECH 需要填写 SNI（serverName）");
    }
    match run_xray_generator(&state, &["tls", "ech", "--serverName", sni]).await {
        Ok(text) => {
            let lines: Vec<&str> = text
                .lines()
                .map(str::trim)
                .filter(|l| !l.is_empty())
                .collect();
            // Stock xray prints a short two-line banner before the two keys:
            // config list on line 2 and server keys on line 4.
            if lines.len() < 4 {
                return fail("Xray TLS ECH 输出格式异常");
            }
            ok(json!({
                "echConfigList": lines[1],
                "echServerKeys": lines[3],
            }))
        }
        Err(err) => fail(err),
    }
}

pub async fn server_cert_hash(State(state): State<AppState>, req: Request) -> Json<Value> {
    let params = match read_params(req).await {
        Ok(params) => params,
        Err(err) => return fail(err.to_string()),
    };
    let cert_file = params
        .get("certFile")
        .map(|value| value.trim())
        .unwrap_or("");
    let cert_content = params.get("certContent").cloned().unwrap_or_default();
    let bytes = if !cert_file.is_empty() {
        let known = match known_cert_files(&state).await {
            Ok(known) => known,
            Err(err) => return fail(format!("读取面板设置失败：{err}")),
        };
        let requested = std::path::PathBuf::from(cert_file);
        let canonical = match requested.canonicalize() {
            Ok(path) => path,
            Err(err) => return fail(format!("证书文件错误：{err}")),
        };
        if !known.contains(&canonical) {
            return fail("证书文件未被任何入站或面板设置引用");
        }
        match tokio::fs::read(&canonical).await {
            Ok(bytes) if bytes.len() <= 1 << 20 => bytes,
            Ok(_) => return fail("证书文件超过 1 MiB"),
            Err(err) => return fail(format!("读取证书失败：{err}")),
        }
    } else if !cert_content.trim().is_empty() {
        cert_content.into_bytes()
    } else {
        return fail("未提供证书");
    };
    match certificate_der_hashes(&bytes) {
        Ok(hashes) => ok(json!(hashes)),
        Err(err) => fail(err),
    }
}

// `xray tls ping` prints one section without SNI and one with it. The SNI
// handshake is the one the inbound will actually present, so prefer it.
fn remote_cert_hashes(stdout: &str) -> Vec<String> {
    let (section, has_sni) = match stdout.rsplit_once("Pinging with SNI") {
        Some((_, rest)) => (rest, true),
        None => (stdout, false),
    };
    let mut hashes = extract_cert_hashes(section);
    if has_sni && hashes.is_empty() {
        hashes = extract_cert_hashes(stdout);
    }
    hashes
}

fn extract_cert_hashes(text: &str) -> Vec<String> {
    let mut hashes: Vec<String> = Vec::new();
    for line in text.lines() {
        let Some((label, value)) = line.split_once("SHA256:") else {
            continue;
        };
        if !label.contains("Cert's ") {
            continue;
        }
        let hash = value.trim().to_ascii_lowercase();
        if hash.len() == 64
            && hash.chars().all(|c| c.is_ascii_hexdigit())
            && !hashes.contains(&hash)
        {
            hashes.push(hash);
        }
    }
    hashes
}

fn split_host_port(raw: &str) -> Option<(String, u16)> {
    let raw = raw.trim();
    if raw.is_empty() || raw.len() > 300 {
        return None;
    }
    if let Some(rest) = raw.strip_prefix('[') {
        let (host, after) = rest.split_once(']')?;
        let port = if after.is_empty() {
            443
        } else {
            after.strip_prefix(':')?.parse::<u16>().ok()?
        };
        return (!host.is_empty() && port > 0).then(|| (host.to_string(), port));
    }
    if !raw.contains(':') || raw.parse::<std::net::IpAddr>().is_ok() {
        return Some((raw.to_string(), 443));
    }
    let (host, port) = raw.rsplit_once(':')?;
    if host.contains(':') {
        return None;
    }
    let port = port.parse::<u16>().ok()?;
    (!host.is_empty() && port > 0).then(|| (host.to_string(), port))
}

fn valid_remote_host(host: &str) -> bool {
    !host.is_empty()
        && host
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '-' | '_' | ':'))
}

pub async fn server_remote_cert_hash(State(state): State<AppState>, req: Request) -> Json<Value> {
    let params = match read_params(req).await {
        Ok(params) => params,
        Err(err) => return fail(err.to_string()),
    };
    let raw = params.get("server").map(|value| value.trim()).unwrap_or("");
    let allow_private = params
        .get("allowPrivate")
        .is_some_and(|value| value == "1" || value.eq_ignore_ascii_case("true"));
    let Some((host, port)) = split_host_port(raw) else {
        return fail("目标地址无效，应为域名或 host:port");
    };
    if !valid_remote_host(&host) {
        return fail("目标地址包含无效字符");
    }
    let addrs = match tokio::time::timeout(
        std::time::Duration::from_secs(5),
        tokio::net::lookup_host((host.as_str(), port)),
    )
    .await
    {
        Err(_) => return fail("解析目标主机超时"),
        Ok(Err(err)) => return fail(format!("无法解析目标主机：{err}")),
        Ok(Ok(addrs)) => addrs.collect::<Vec<_>>(),
    };
    let Some(address) = addrs.first().copied() else {
        return fail("目标主机没有可用地址");
    };
    if !allow_private && crate::outbound_subs::blocked_ip(address.ip()) {
        // The frontend confirms with allowPrivate=true after showing this flag.
        return Json(json!({
            "success": false,
            "msg": "目标地址属于内网或回环地址，确认后才能访问",
            "obj": { "privateTarget": true },
        }));
    }
    let target = if host.contains(':') {
        format!("[{host}]:{port}")
    } else {
        format!("{host}:{port}")
    };
    let mut command = tokio::process::Command::new(&state.cfg.xray_bin);
    // The resolved IP is pinned so the TLS handshake cannot be rebound to a
    // different address between the guard and the probe.
    command
        .args(["tls", "ping", "-ip", &address.ip().to_string(), &target])
        .kill_on_drop(true);
    let output =
        match tokio::time::timeout(std::time::Duration::from_secs(20), command.output()).await {
            Err(_) => return fail("获取远程证书超时"),
            Ok(Err(err)) => return fail(format!("运行 Xray TLS 探测失败：{err}")),
            Ok(Ok(output)) => output,
        };
    let stdout = String::from_utf8_lossy(&output.stdout);
    let hashes = remote_cert_hashes(&stdout);
    if hashes.is_empty() {
        let stderr = String::from_utf8_lossy(&output.stderr);
        let detail = if stderr.trim().is_empty() {
            stdout.trim()
        } else {
            stderr.trim()
        };
        return fail(format!(
            "未能从远程服务获取证书 SHA-256{}",
            if detail.is_empty() {
                String::new()
            } else {
                format!("：{detail}")
            }
        ));
    }
    ok(json!(hashes))
}

async fn known_cert_files(state: &AppState) -> Result<HashSet<std::path::PathBuf>, anyhow::Error> {
    let mut known = HashSet::new();
    for inbound in db::inbounds::list(&state.db).await? {
        collect_cert_files(&inbound.stream_settings.0, &mut known);
    }
    let settings = db::settings::ui_settings(&state.db).await?;
    if let Some(path) = settings.get("webCertFile").and_then(Value::as_str) {
        if !path.trim().is_empty() {
            if let Ok(path) = std::path::PathBuf::from(path).canonicalize() {
                known.insert(path);
            }
        }
    }
    Ok(known)
}

fn collect_cert_files(stream: &Value, known: &mut HashSet<std::path::PathBuf>) {
    let Some(certs) = stream
        .get("tlsSettings")
        .and_then(|tls| tls.get("certificates"))
        .and_then(Value::as_array)
    else {
        return;
    };
    for cert in certs {
        let Some(path) = cert.get("certificateFile").and_then(Value::as_str) else {
            continue;
        };
        if let Ok(path) = std::path::PathBuf::from(path).canonicalize() {
            known.insert(path);
        }
    }
}

fn certificate_der_hashes(bytes: &[u8]) -> Result<Vec<String>, String> {
    use base64::Engine as _;
    use sha2::{Digest, Sha256};
    let mut hashes = Vec::new();
    let text = String::from_utf8_lossy(bytes);
    let mut rest = text.as_ref();
    let begin = "-----BEGIN CERTIFICATE-----";
    let end = "-----END CERTIFICATE-----";
    while let Some(start) = rest.find(begin) {
        let after = &rest[start + begin.len()..];
        let Some(stop) = after.find(end) else {
            return Err("PEM 证书格式不完整".into());
        };
        let der = base64::engine::general_purpose::STANDARD
            .decode(after[..stop].split_whitespace().collect::<String>())
            .map_err(|err| format!("decode PEM certificate: {err}"))?;
        hashes.push(hex::encode(Sha256::digest(&der)));
        rest = &after[stop + end.len()..];
    }
    if hashes.is_empty() {
        if bytes.is_empty() {
            return Err("证书内容为空".into());
        }
        hashes.push(hex::encode(Sha256::digest(bytes)));
    }
    Ok(hashes)
}

#[cfg(test)]
mod security_helper_tests {
    use super::{
        certificate_der_hashes, parse_key_pair_output, remote_cert_hashes, split_host_port,
    };

    #[test]
    fn parses_hashes_from_the_sni_section() {
        let leaf = "a".repeat(64);
        let ca = "b".repeat(64);
        let other = "c".repeat(64);
        let output = format!(
            "TLS ping: example.com:443\nCert's leaf SHA256:\t{other}\n-------------------\n\
             Pinging with SNI\nHandshake succeeded\n\
             Cert's leaf SHA256:\t{leaf}\n\
             Cert's CA <Root> SHA256:\t{ca}\nTLS ping finished\n"
        );
        assert_eq!(remote_cert_hashes(&output), vec![leaf, ca]);
    }

    #[test]
    fn splits_host_port_variants() {
        assert_eq!(
            split_host_port("example.com"),
            Some(("example.com".into(), 443))
        );
        assert_eq!(
            split_host_port("example.com:8443"),
            Some(("example.com".into(), 8443))
        );
        assert_eq!(
            split_host_port("[2001:db8::1]:8443"),
            Some(("2001:db8::1".into(), 8443))
        );
        assert_eq!(
            split_host_port("2001:db8::1"),
            Some(("2001:db8::1".into(), 443))
        );
        assert_eq!(split_host_port("example.com:"), None);
        assert_eq!(split_host_port("example.com:0"), None);
        assert_eq!(split_host_port("https://example.com"), None);
    }

    #[test]
    fn parses_labelled_key_pair_output() {
        let (first, second) = parse_key_pair_output("Seed: abc\nVerify: def\n").expect("parsed");
        assert_eq!((first.as_str(), second.as_str()), ("abc", "def"));
        assert!(parse_key_pair_output("not a key").is_none());
    }

    #[test]
    fn hashes_pem_certificates_and_raw_der() {
        use sha2::{Digest, Sha256};
        let der = [0u8, 1, 2, 3];
        let expected = hex::encode(Sha256::digest(der));
        let raw = certificate_der_hashes(&der).unwrap();
        assert_eq!(raw, vec![expected.clone()]);
        let pem = b"-----BEGIN CERTIFICATE-----\nAAECAw==\n-----END CERTIFICATE-----\n";
        assert_eq!(certificate_der_hashes(pem).unwrap(), vec![expected]);
        assert!(certificate_der_hashes(b"").is_err());
    }
}
