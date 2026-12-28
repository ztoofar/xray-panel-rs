use axum::{
    extract::{Request, State},
    Extension, Json,
};
use serde_json::{json, Value};

use crate::{
    api::compat::{
        coerce_form_value, fail, ok, ok_msg, read_params, stored_settings, template_string,
    },
    auth::{self, AuthCtx, SESSION_TTL},
    db::{self, models::now},
    error::AppResult,
    state::AppState,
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
    let outbound_test_url = crate::api::outbound_test::configured_test_url(&state).await;
    object.insert("outboundTestUrl".into(), json!(outbound_test_url));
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
    if let Some(raw) = params.get("outboundTestUrl").cloned() {
        let normalized = match crate::api::outbound_test::normalize_test_url(&raw) {
            Ok(url) => url,
            Err(err) => return Ok(fail(err)),
        };
        db::settings::set(
            &state.db,
            crate::api::outbound_test::TEST_URL_KEY,
            &normalized,
        )
        .await?;
        outbound_check_changed = true;
    }
    let mut object = stored_settings(&db::settings::get_all(&state.db).await?);

    // Saving panel settings never restarts anything. The Xray page has its
    // own save endpoint; here we only persist values that take effect on the
    // next "restart panel" click or on the next background tick.
    for (key, value) in params {
        if key == "xrayTemplateConfig" || key == "outboundTestUrl" {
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
    Ok(ok_msg("面板设置已保存", Value::Null))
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
    Ok(ok_msg("账号凭据已更新，请重新登录", Value::Null))
}

pub async fn setting_restart_panel() -> Json<Value> {
    tracing::info!("panel restart requested");
    tokio::spawn(async {
        tokio::time::sleep(std::time::Duration::from_millis(400)).await;
        std::process::exit(1);
    });
    ok_msg("面板正在重启，请稍后刷新", Value::Null)
}

pub async fn setting_2fa_status(State(state): State<AppState>) -> Json<Value> {
    let (enabled, _) = crate::totp::load_state(&state.db).await;
    ok(json!({
        "enabled": enabled,
        "disabledByEnv": state.cfg.disable_2fa,
    }))
}

pub async fn setting_2fa_setup(
    State(state): State<AppState>,
    Extension(ctx): Extension<AuthCtx>,
) -> AppResult<Json<Value>> {
    let username = db::users::get(&state.db, ctx.user_id)
        .await?
        .map(|u| u.username)
        .unwrap_or_else(|| "admin".into());
    let secret = crate::totp::generate_secret();
    let uri = crate::totp::otpauth_uri(&username, &secret);
    Ok(ok(json!({
        "secret": secret,
        "uri": uri,
        "username": username,
    })))
}

pub async fn setting_2fa_enable(
    State(state): State<AppState>,
    Extension(ctx): Extension<AuthCtx>,
    req: Request,
) -> AppResult<Json<Value>> {
    let params = read_params(req).await?;
    let current_password = params.get("currentPassword").cloned().unwrap_or_default();
    let raw_secret = params.get("secret").cloned().unwrap_or_default();
    let code = params.get("code").cloned().unwrap_or_default();

    let Some(user) = db::users::get(&state.db, ctx.user_id).await? else {
        return Ok(fail("当前用户不存在"));
    };
    if !auth::verify_password(&current_password, &user.password_hash) {
        return Ok(fail("当前密码错误"));
    }
    let Some(secret) = crate::totp::normalize_secret(&raw_secret) else {
        return Ok(fail("两步验证密钥格式无效"));
    };
    if !crate::totp::verify_code(&secret, &code, now()) {
        return Ok(fail("两步验证码错误，请检查手机与服务器时间是否同步"));
    }
    crate::totp::enable(&state.db, &secret)
        .await
        .map_err(crate::error::AppError::Internal)?;
    tracing::info!(username = %user.username, "2FA enabled");
    Ok(ok_msg("两步验证已开启", json!({ "enabled": true })))
}

pub async fn setting_2fa_disable(
    State(state): State<AppState>,
    Extension(ctx): Extension<AuthCtx>,
    req: Request,
) -> AppResult<Json<Value>> {
    let params = read_params(req).await?;
    let current_password = params.get("currentPassword").cloned().unwrap_or_default();
    let code = params.get("code").cloned().unwrap_or_default();

    let Some(user) = db::users::get(&state.db, ctx.user_id).await? else {
        return Ok(fail("当前用户不存在"));
    };
    if !auth::verify_password(&current_password, &user.password_hash) {
        return Ok(fail("当前密码错误"));
    }
    let (enabled, secret) = crate::totp::load_state(&state.db).await;
    if enabled && !state.cfg.disable_2fa {
        let valid = secret
            .as_deref()
            .is_some_and(|s| crate::totp::verify_code(s, &code, now()));
        if !valid {
            return Ok(fail("两步验证码错误"));
        }
    }
    crate::totp::disable(&state.db)
        .await
        .map_err(crate::error::AppError::Internal)?;
    tracing::info!(username = %user.username, "2FA disabled");
    Ok(ok_msg("两步验证已关闭", json!({ "enabled": false })))
}
