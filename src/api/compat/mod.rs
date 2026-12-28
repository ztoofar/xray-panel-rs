mod clients;
mod inbounds;
mod server;
#[cfg(test)]
mod tests;
mod xray;

pub use clients::*;
pub use inbounds::*;
pub use server::*;
use std::{collections::HashMap, net::SocketAddr};
pub use xray::*;

use axum::{
    body::to_bytes,
    extract::{ConnectInfo, FromRequest, Multipart, Path, Request, State},
    http::{
        header::{CONTENT_TYPE, SET_COOKIE},
        HeaderMap, HeaderValue,
    },
    response::{IntoResponse, Response},
    Json,
};
use serde_json::{json, Map, Value};

use crate::{
    auth::{self, SESSION_COOKIE},
    db::{self, models::now},
    error::AppResult,
    service,
    state::AppState,
};

pub(super) const CSRF_COOKIE: &str = "xpanel_csrf";
const VERSION: &str = env!("CARGO_PKG_VERSION");

pub(crate) fn ok(obj: Value) -> Json<Value> {
    Json(json!({ "success": true, "msg": "", "obj": obj }))
}

pub(crate) fn ok_msg(msg: impl Into<String>, obj: Value) -> Json<Value> {
    Json(json!({ "success": true, "msg": msg.into(), "obj": obj }))
}

pub(crate) fn fail(msg: impl Into<String>) -> Json<Value> {
    Json(json!({ "success": false, "msg": msg.into(), "obj": null }))
}

pub(crate) async fn read_params(req: Request) -> AppResult<HashMap<String, String>> {
    let content_type = req
        .headers()
        .get(CONTENT_TYPE)
        .and_then(|value| value.to_str().ok())
        .unwrap_or("")
        .to_ascii_lowercase();
    // 3x-ui forms (inbound enable switch, backup upload) post multipart, which
    // the urlencoded fallback cannot parse.
    if content_type.contains("multipart/form-data") {
        let mut multipart = Multipart::from_request(req, &()).await.map_err(|err| {
            crate::error::AppError::BadRequest(format!("读取 multipart 失败：{err}"))
        })?;
        let mut params = HashMap::new();
        while let Some(field) = multipart.next_field().await.map_err(|err| {
            crate::error::AppError::BadRequest(format!("读取 multipart 字段失败：{err}"))
        })? {
            let name = field.name().unwrap_or_default().to_string();
            let value = field.text().await.map_err(|err| {
                crate::error::AppError::BadRequest(format!("读取 multipart 值失败：{err}"))
            })?;
            params.insert(name, value);
        }
        return Ok(params);
    }
    let bytes = to_bytes(req.into_body(), 2 << 20)
        .await
        .map_err(|err| crate::error::AppError::BadRequest(format!("读取请求内容失败：{err}")))?;
    if content_type.contains("application/json") {
        let value: Value = serde_json::from_slice(&bytes)
            .map_err(|err| crate::error::AppError::BadRequest(format!("JSON 格式无效：{err}")))?;
        let mut params = HashMap::new();
        if let Some(object) = value.as_object() {
            for (key, value) in object {
                let text = match value {
                    Value::String(text) => text.clone(),
                    other => other.to_string(),
                };
                params.insert(key.clone(), text);
            }
        }
        Ok(params)
    } else {
        let text = String::from_utf8_lossy(&bytes);
        serde_urlencoded::from_str(&text)
            .map_err(|err| crate::error::AppError::BadRequest(format!("表单格式无效：{err}")))
    }
}

pub async fn csrf_token(State(state): State<AppState>, headers: HeaderMap) -> Response {
    if let Some(token) = auth::cookie(&headers, SESSION_COOKIE) {
        if let Ok(Some(session)) = db::sessions::find(&state.db, &auth::hash_token(&token)).await {
            if session.expires_at > now() {
                return ok(Value::String(session.csrf)).into_response();
            }
        }
    }
    let token = auth::cookie(&headers, CSRF_COOKIE)
        .filter(|token| !token.is_empty())
        .unwrap_or_else(|| auth::random_token(24));
    let mut response = ok(Value::String(token.clone())).into_response();
    response.headers_mut().append(
        SET_COOKIE,
        HeaderValue::from_str(&format!(
            "{CSRF_COOKIE}={token}; Path=/; HttpOnly; SameSite=Lax"
        ))
        .expect("csrf cookie"),
    );
    response
}

pub async fn get_two_factor_enable(State(state): State<AppState>) -> Json<Value> {
    if state.cfg.disable_2fa {
        return ok(json!(false));
    }
    let (enabled, _) = crate::totp::load_state(&state.db).await;
    ok(json!(enabled))
}

pub async fn login(
    State(state): State<AppState>,
    ConnectInfo(addr): ConnectInfo<SocketAddr>,
    req: Request,
) -> Response {
    let ip = addr.ip();
    let headers = req.headers().clone();
    let real_ip = crate::notify::real_ip(&headers, ip);
    let params = match read_params(req).await {
        Ok(params) => params,
        Err(err) => return err.into_response(),
    };
    let username = params.get("username").cloned().unwrap_or_default();
    let password = params.get("password").cloned().unwrap_or_default();
    if username.trim().is_empty() || password.is_empty() {
        tracing::debug!(%ip, "compat login rejected: empty credentials");
        return fail("用户名或密码不能为空").into_response();
    }
    if super::auth::is_rate_limited(&state, ip).await {
        tracing::warn!(%ip, "panel login rate limited");
        return fail("登录尝试过于频繁，请稍后再试").into_response();
    }

    let user = match db::users::find_by_username(&state.db, username.trim()).await {
        Ok(user) => user,
        Err(err) => {
            tracing::error!(error = %err, "compat login lookup failed");
            return fail("服务器内部错误").into_response();
        }
    };
    // Hash even for an unknown user so latency cannot reveal which usernames exist.
    let verified = match &user {
        Some(user) => auth::verify_password(&password, &user.password_hash),
        None => {
            let _ = auth::verify_password(&password, super::auth::dummy_hash());
            false
        }
    };
    let Some(user) = user.filter(|_| verified) else {
        tracing::warn!(username = ?username.trim(), %ip, "panel login failed");
        super::auth::record_failure(&state, ip).await;
        crate::notify::spawn_failed_login(state.clone(), real_ip, username.trim(), "兼容登录");
        return fail("用户名或密码错误").into_response();
    };
    if !state.cfg.disable_2fa {
        let (enabled, secret) = crate::totp::load_state(&state.db).await;
        if enabled {
            let code = params
                .get("twoFactorCode")
                .or_else(|| params.get("loginSecret"))
                .map(|v| v.trim())
                .unwrap_or("");
            if code.is_empty() {
                return Json(json!({
                    "success": false,
                    "msg": "请输入两步验证码",
                    "obj": { "twoFactorRequired": true },
                }))
                .into_response();
            }
            let valid = secret
                .as_deref()
                .is_some_and(|s| crate::totp::verify_code(s, code, now()));
            if !valid {
                tracing::warn!(username = ?user.username, %ip, "compat login 2FA failed");
                super::auth::record_failure(&state, ip).await;
                crate::notify::spawn_failed_login(
                    state.clone(),
                    real_ip,
                    &user.username,
                    "两步验证失败",
                );
                return Json(json!({
                    "success": false,
                    "msg": "两步验证码错误",
                    "obj": { "twoFactorRequired": true },
                }))
                .into_response();
            }
        }
    }

    super::auth::clear_failures(&state, ip).await;

    let csrf = auth::cookie(&headers, CSRF_COOKIE)
        .filter(|token| !token.is_empty())
        .unwrap_or_else(|| auth::random_token(24));
    let token = auth::random_token(32);
    let ts = now();
    let ttl = db::settings::session_ttl_secs(&state.db).await;
    if let Err(err) = db::sessions::create(
        &state.db,
        &auth::hash_token(&token),
        user.id,
        &csrf,
        ts,
        ts + ttl,
    )
    .await
    {
        tracing::error!(error = %err, "compat session create failed");
        return fail("服务器内部错误").into_response();
    }
    tracing::info!(username = ?user.username, %ip, "panel login succeeded");

    let mut response = ok_msg("登录成功", Value::Null).into_response();
    response.headers_mut().append(
        SET_COOKIE,
        HeaderValue::from_str(&auth::session_cookie(&token, ttl, state.cfg.secure_cookie))
            .expect("session cookie"),
    );
    response.headers_mut().append(
        SET_COOKIE,
        HeaderValue::from_str(&format!(
            "{CSRF_COOKIE}={csrf}; Path=/; HttpOnly; SameSite=Lax"
        ))
        .expect("csrf cookie"),
    );
    response
}

pub async fn logout(
    State(state): State<AppState>,
    ConnectInfo(addr): ConnectInfo<SocketAddr>,
    headers: HeaderMap,
) -> Response {
    if let Some(token) = auth::cookie(&headers, SESSION_COOKIE) {
        let hash = auth::hash_token(&token);
        if let Ok(Some(session)) = db::sessions::find(&state.db, &hash).await {
            tracing::info!(username = ?session.username, ip = %addr.ip(), "panel logout");
        }
        let _ = db::sessions::delete(&state.db, &hash).await;
    }
    let mut response = ok_msg("已退出登录", Value::Null).into_response();
    response.headers_mut().append(
        SET_COOKIE,
        HeaderValue::from_str(&auth::clear_cookie()).expect("cookie"),
    );
    response
}

pub async fn status() -> Json<Value> {
    ok(json!({ "version": VERSION, "dbType": "sqlite" }))
}

pub async fn hosts_list() -> Json<Value> {
    ok(json!([]))
}

pub async fn stub(method: axum::http::Method, Path(rest): Path<String>) -> Json<Value> {
    if !matches!(method, axum::http::Method::GET | axum::http::Method::HEAD) {
        return fail("当前面板尚未支持此功能");
    }
    let obj = if rest.contains("history")
        || rest.contains("logs")
        || rest.contains("Observatory")
        || rest.contains("apiTokens")
        || rest.contains("geodata")
        || rest.contains("CertFiles")
        || rest.ends_with("list")
    {
        json!([])
    } else {
        Value::Null
    };
    ok(obj)
}

pub(super) fn stored_settings(values: &HashMap<String, String>) -> Map<String, Value> {
    values
        .get("x3ui_settings")
        .and_then(|raw| serde_json::from_str::<Value>(raw).ok())
        .and_then(|value| value.as_object().cloned())
        .unwrap_or_default()
}

pub(super) fn form_bool(value: Option<&String>) -> bool {
    value.is_some_and(|value| value == "true" || value == "1")
}

pub(super) fn coerce_form_value(value: &str) -> Value {
    match value {
        "true" => json!(true),
        "false" => json!(false),
        _ => match value.parse::<i64>() {
            Ok(number) => json!(number),
            Err(_) => json!(value),
        },
    }
}

pub(super) async fn template_string(state: &AppState) -> String {
    match service::editable_config_value(state).await {
        Ok(config) => serde_json::to_string(&config).unwrap_or_else(|_| "{}".into()),
        Err(_) => service::load_extra(state)
            .await
            .map(|extra| serde_json::to_string(&extra).unwrap_or_else(|_| "{}".into()))
            .unwrap_or_else(|_| "{}".into()),
    }
}

pub(super) fn json_string_list(params: &HashMap<String, String>, key: &str) -> Vec<String> {
    let Some(raw) = params.get(key) else {
        return Vec::new();
    };
    if let Ok(Value::Array(items)) = serde_json::from_str::<Value>(raw) {
        return items
            .into_iter()
            .filter_map(|item| item.as_str().map(str::to_string))
            .collect();
    }
    raw.split(',')
        .map(str::trim)
        .filter(|item| !item.is_empty())
        .map(str::to_string)
        .collect()
}

pub(super) fn json_i64_list(params: &HashMap<String, String>, key: &str) -> Vec<i64> {
    let Some(raw) = params.get(key) else {
        return Vec::new();
    };
    if let Ok(Value::Array(items)) = serde_json::from_str::<Value>(raw) {
        return items
            .into_iter()
            .filter_map(|item| {
                item.as_i64()
                    .or_else(|| item.as_str().and_then(|v| v.parse().ok()))
            })
            .collect();
    }
    raw.split(',')
        .filter_map(|item| item.trim().parse().ok())
        .collect()
}
