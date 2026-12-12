use axum::{
    extract::{Query, State},
    Json,
};
use serde::Deserialize;
use serde_json::{json, Value};

use crate::{
    error::{AppError, AppResult},
    service,
    state::AppState,
};

#[derive(Debug, Deserialize)]
pub struct LogQuery {
    pub limit: Option<usize>,
}

pub async fn status(State(state): State<AppState>) -> Json<Value> {
    let status = state.xray.status().await;
    Json(json!({
        "status": status,
        "configPath": state.cfg.xray_config,
        "apiAddress": state.cfg.xray_api_addr,
    }))
}

pub async fn config(State(state): State<AppState>) -> AppResult<Json<Value>> {
    let config = service::config_value(&state)
        .await
        .map_err(|err| AppError::BadRequest(format!("生成 Xray 配置失败：{err}")))?;
    Ok(Json(config))
}

pub async fn test(State(state): State<AppState>) -> AppResult<Json<Value>> {
    service::test_current(&state)
        .await
        .map_err(|err| AppError::BadRequest(format!("Xray 配置校验失败：{err}")))?;
    Ok(Json(json!({ "ok": true })))
}

pub async fn restart(State(state): State<AppState>) -> AppResult<Json<Value>> {
    service::restart_xray(&state)
        .await
        .map_err(|err| AppError::Apply(format!("重启失败：{err}")))?;
    let status = state.xray.status().await;
    Ok(Json(json!({ "ok": true, "status": status })))
}

pub async fn new_x25519(State(state): State<AppState>) -> AppResult<Json<Value>> {
    let (private_key, public_key) = crate::api::compat::generate_x25519(&state)
        .await
        .map_err(AppError::Apply)?;
    Ok(Json(
        json!({ "privateKey": private_key, "publicKey": public_key }),
    ))
}

pub async fn logs(State(state): State<AppState>, Query(query): Query<LogQuery>) -> Json<Value> {
    let limit = query.limit.unwrap_or(200).clamp(1, 500);
    let buffer = state.xray_logs.lock().await;
    let skip = buffer.len().saturating_sub(limit);
    let lines = buffer
        .iter()
        .skip(skip)
        .map(|entry| entry.line.clone())
        .collect::<Vec<_>>();
    Json(json!({ "lines": lines }))
}
