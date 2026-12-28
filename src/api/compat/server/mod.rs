mod crypto;
mod settings;

#[cfg(test)]
pub(super) use crypto::vless_enc_auths;
pub use crypto::{
    generate_x25519, server_cert_hash, server_new_ech_cert, server_new_mldsa65,
    server_new_mlkem768, server_new_uuid, server_new_vless_enc, server_new_x25519,
    server_remote_cert_hash,
};
pub use settings::{
    default_json_config, factory_defaults, setting_2fa_disable, setting_2fa_enable,
    setting_2fa_setup, setting_2fa_status, setting_all, setting_defaults, setting_restart_panel,
    setting_update, setting_update_user,
};

use axum::{
    extract::{Path, Request, State},
    Json,
};
use serde_json::{json, Value};

use super::{fail, ok, ok_msg, read_params};
use crate::{
    api::{logs, public_ip},
    db::models::now,
    error::AppResult,
    service,
    state::AppState,
    sys,
};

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
        Ok(()) => ok_msg("Xray 重启成功", Value::Null),
        Err(err) => fail(format!("重启 Xray 失败：{err}")),
    }
}

pub async fn server_stop_xray(State(state): State<AppState>) -> Json<Value> {
    tracing::info!("xray stop requested from dashboard");
    state.xray.stop().await;
    ok_msg("Xray 已停止", Value::Null)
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
        Ok(()) => ok_msg(
            format!("Xray {} 安装并启动成功", version.trim()),
            Value::Null,
        ),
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
        Ok(info) => ok_msg("面板更新已启动", info),
        Err(err) => fail(format!("更新面板失败：{err:#}")),
    }
}

pub async fn server_update_geofile_all(State(state): State<AppState>) -> Json<Value> {
    match crate::updates::update_geofile(&state, None).await {
        Ok(count) => ok_msg(
            format!("已更新 {count} 个 Geofile"),
            json!({ "installed": count }),
        ),
        Err(err) => fail(format!("更新 Geofiles 失败：{err:#}")),
    }
}

pub async fn server_update_geofile_one(
    State(state): State<AppState>,
    Path(file): Path<String>,
) -> Json<Value> {
    match crate::updates::update_geofile(&state, Some(file.trim())).await {
        Ok(count) => ok_msg(
            format!("已更新 Geofile（共 {count} 个）"),
            json!({ "installed": count }),
        ),
        Err(err) => fail(format!("更新 Geofile 失败：{err:#}")),
    }
}
