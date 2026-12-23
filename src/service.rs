use anyhow::{bail, Context};
use serde_json::Value;
use sha2::{Digest, Sha256};

use crate::{
    db, outbound_subs,
    state::AppState,
    xray::{
        config::build_config,
        handler,
        supervisor::{test_config, unique_temp_config_path, write_config_bytes},
    },
};

/// What the running Xray was last started (or hot-updated) with. Lives behind
/// `AppState::applied`, whose mutex also serializes every apply so two
/// writers can never interleave "read DB → write file → restart" and leave
/// an older config live (DECISIONS D072).
#[derive(Debug, Default)]
pub struct AppliedConfig {
    /// SHA-256 of the exact bytes in the live config file; `None` when the
    /// running process is not known to match the file.
    hash: Option<[u8; 32]>,
}

/// How an apply reached the desired config.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ApplyOutcome {
    /// The generated config equals the running one; nothing was touched.
    Unchanged,
    /// Only users were added, via HandlerService; no connection was cut.
    HotAdded(usize),
    /// The config was written and Xray restarted.
    Restarted,
}

fn digest(bytes: &[u8]) -> [u8; 32] {
    Sha256::digest(bytes).into()
}

pub async fn load_extra(state: &AppState) -> anyhow::Result<Value> {
    let raw = db::settings::get(&state.db, "xray_extra")
        .await?
        .unwrap_or_else(|| "{}".into());
    let mut extra: Value = serde_json::from_str(&raw).context("xray_extra 不是有效的 JSON")?;
    if !extra.is_object() {
        bail!("xray_extra 必须为 JSON 对象");
    }
    crate::xray::config::normalize_extra_outbounds(&mut extra);
    Ok(extra)
}

pub async fn clients_with_inbounds(state: &AppState) -> anyhow::Result<Vec<db::models::Client>> {
    let mut clients = db::clients::list_all(&state.db).await?;
    let associations = db::client_inbounds::all(&state.db).await?;
    for client in &mut clients {
        client.inbound_ids = associations
            .get(&client.id)
            .cloned()
            .unwrap_or_else(|| vec![client.inbound_id]);
    }
    Ok(clients)
}

pub async fn config_value(state: &AppState) -> anyhow::Result<Value> {
    state_config(state, false).await
}

// What the Xray page edits: the effective config minus blocks the panel owns
// (inbounds are DB-backed, api/stats are generated). This keeps the advanced
// JSON editor from showing values that a save would silently discard.
pub async fn editable_config_value(state: &AppState) -> anyhow::Result<Value> {
    let mut config = config_value(state).await?;
    if let Some(object) = config.as_object_mut() {
        object.remove("inbounds");
        object.remove("api");
        object.remove("stats");
    }
    Ok(config)
}

// `runtime` expands per-client routing rules to the attachment identities that
// actually exist in Xray. API responses keep the panel email so the UI never
// shows "12:alice".
async fn state_config(state: &AppState, runtime: bool) -> anyhow::Result<Value> {
    let inbounds = db::inbounds::list_enabled(&state.db).await?;
    let clients = clients_with_inbounds(state).await?;
    let extra = load_extra(state).await?;
    build_config(
        &inbounds,
        &clients,
        &extra,
        state.cfg.xray_api_port(),
        runtime,
    )
}

pub async fn test_extra(state: &AppState, extra: &Value) -> anyhow::Result<()> {
    let inbounds = db::inbounds::list_enabled(&state.db).await?;
    let clients = clients_with_inbounds(state).await?;
    // The runtime config also carries subscription outbounds, so a template
    // save must be validated against the same merged view.
    let mut extra = extra.clone();
    let (prepend, append) = outbound_subs::active_split(state).await?;
    outbound_subs::merge_into_extra(&mut extra, &prepend, &append);
    let disabled = db::outbounds::disabled_tags(&state.db).await?;
    crate::xray::config::apply_disabled_outbounds(&mut extra, &disabled);
    let audit_enabled = crate::audit::load_settings(&state.db).await.enabled;
    crate::audit::apply_to_extra(&mut extra, &state.cfg, audit_enabled);
    let config = build_config(&inbounds, &clients, &extra, state.cfg.xray_api_port(), true)?;
    write_test_config(state, &config).await
}

pub async fn test_current(state: &AppState) -> anyhow::Result<()> {
    let extra = load_extra(state).await?;
    test_extra(state, &extra).await
}

async fn write_test_config(state: &AppState, config: &Value) -> anyhow::Result<()> {
    let path = unique_temp_config_path(&state.cfg.xray_config, "test");
    if let Some(parent) = path.parent() {
        if !parent.as_os_str().is_empty() {
            tokio::fs::create_dir_all(parent).await.ok();
        }
    }
    tokio::fs::write(&path, serde_json::to_vec_pretty(config)?).await?;
    let result = test_config(&state.cfg, &path).await;
    let _ = tokio::fs::remove_file(&path).await;
    result
}

// The exact config Xray would run, including subscription outbounds. Callers
// that inspect outbounds (connectivity checks) must see the merged view.
pub async fn runtime_config_value(state: &AppState) -> anyhow::Result<Value> {
    let inbounds = db::inbounds::list_enabled(&state.db).await?;
    let clients = clients_with_inbounds(state).await?;
    let mut extra = load_extra(state).await?;
    let (prepend, append) = outbound_subs::active_split(state).await?;
    outbound_subs::merge_into_extra(&mut extra, &prepend, &append);
    let disabled = db::outbounds::disabled_tags(&state.db).await?;
    crate::xray::config::apply_disabled_outbounds(&mut extra, &disabled);
    let audit_enabled = crate::audit::load_settings(&state.db).await.enabled;
    crate::audit::apply_to_extra(&mut extra, &state.cfg, audit_enabled);
    build_config(&inbounds, &clients, &extra, state.cfg.xray_api_port(), true)
}

/// Bring Xray in line with the database, restarting only when needed:
/// identical config → no-op; pure client additions → HandlerService AddUser;
/// anything else (including any removed/disabled/changed client, whose live
/// connections must be cut) → write + restart.
pub async fn apply(state: &AppState) -> anyhow::Result<()> {
    apply_with(state, false).await.map(|_| ())
}

/// Always write and restart, for the explicit "restart Xray" actions.
pub async fn restart_xray(state: &AppState) -> anyhow::Result<()> {
    apply_with(state, true).await.map(|_| ())
}

pub async fn apply_with(state: &AppState, force: bool) -> anyhow::Result<ApplyOutcome> {
    let mut applied = state.applied.lock().await;
    let config = runtime_config_value(state).await?;
    let bytes = serde_json::to_vec_pretty(&config).context("序列化 Xray 配置失败")?;
    let hash = digest(&bytes);

    let running = !force && state.xray.status().await.running;
    if let (true, Some(old_hash)) = (running, applied.hash) {
        if old_hash == hash {
            tracing::debug!("xray config unchanged; skip restart");
            return Ok(ApplyOutcome::Unchanged);
        }
        if let Some(additions) = hot_plan(state, old_hash, &config).await {
            write_config_bytes(&state.cfg, &bytes).await?;
            match handler::add_users(&state.cfg.xray_api_url(), &additions).await {
                Ok(()) => {
                    applied.hash = Some(hash);
                    tracing::info!(added = additions.len(), "xray users added without restart");
                    return Ok(ApplyOutcome::HotAdded(additions.len()));
                }
                Err(err) => {
                    // The file already holds the new config; a restart makes
                    // the process match it whatever was half-applied.
                    tracing::warn!(error = %err, "hot add users failed; restarting xray");
                    return restart_with(state, &mut applied, hash).await;
                }
            }
        }
    }

    write_config_bytes(&state.cfg, &bytes).await?;
    restart_with(state, &mut applied, hash).await
}

async fn restart_with(
    state: &AppState,
    applied: &mut AppliedConfig,
    hash: [u8; 32],
) -> anyhow::Result<ApplyOutcome> {
    applied.hash = None;
    state
        .xray
        .restart()
        .await
        .map_err(|err| anyhow::anyhow!("重启 Xray 失败：{err}"))?;
    applied.hash = Some(hash);
    Ok(ApplyOutcome::Restarted)
}

/// Users to add when the running config can reach `new` by additions only.
/// The live file is re-read from disk instead of being kept in memory, and
/// must still hash to what the running process was started with.
async fn hot_plan(
    state: &AppState,
    old_hash: [u8; 32],
    new: &Value,
) -> Option<Vec<handler::UserAddition>> {
    let old_bytes = tokio::fs::read(&state.cfg.xray_config).await.ok()?;
    if digest(&old_bytes) != old_hash {
        return None;
    }
    let old: Value = serde_json::from_slice(&old_bytes).ok()?;
    handler::plan_user_additions(&old, new)
}

pub async fn apply_on_start(state: &AppState) {
    match restart_xray(state).await {
        Ok(()) => tracing::info!("xray config applied on startup"),
        Err(err) => tracing::warn!(error = %err, "could not apply xray config on startup"),
    }
}
