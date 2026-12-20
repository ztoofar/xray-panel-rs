use std::{
    collections::HashMap,
    fs::OpenOptions,
    io::{BufRead, BufReader, Read, Seek, SeekFrom},
    net::IpAddr,
    path::{Path, PathBuf},
    time::{Duration, Instant},
};

use anyhow::Result;
use chrono::{Local, NaiveDateTime, TimeZone};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use sha2::{Digest, Sha256};

use crate::{
    config::Config,
    db::{
        self,
        audit::{AuditClientIpBatchRow, AuditHitBatchRow},
        models::now,
        Db,
    },
    notify, service,
    state::AppState,
    xray::identity::split_stat_email,
};

pub const SETTING_AUDIT_ENABLED: &str = "audit_enabled";
pub const SETTING_AUDIT_RETENTION_DAYS: &str = "audit_retention_days";
pub const SETTING_AUDIT_IGNORE_IPS: &str = "audit_ignore_ips";
pub const SETTING_AUDIT_MAX_LOG_SIZE_MB: &str = "audit_max_log_size_mb";
const SETTING_CURSOR_PATH: &str = "audit_log_cursor_path";
const SETTING_CURSOR_OFFSET: &str = "audit_log_cursor_offset";
const SETTING_CURSOR_FP: &str = "audit_log_cursor_fp";
/// Number of leading bytes hashed to detect file replacement / rotation across
/// panel restarts even when the new file grows past the saved offset.
const CURSOR_FP_BYTES: usize = 256;

pub const DEFAULT_RETENTION_DAYS: i64 = 30;
pub const MIN_RETENTION_DAYS: i64 = 1;
pub const MAX_RETENTION_DAYS: i64 = 365;

pub const DEFAULT_MAX_LOG_SIZE_MB: i64 = 20;
pub const MIN_MAX_LOG_SIZE_MB: i64 = 1;
pub const MAX_MAX_LOG_SIZE_MB: i64 = 10_240;

/// Managed Xray access log filename placed inside `panel_log_dir`.
pub const MANAGED_ACCESS_LOG_NAME: &str = "xray-access-audit.log";

/// Poll interval while audit is enabled.
const POLL_INTERVAL: Duration = Duration::from_secs(10);
/// Prune interval for expired daily rows.
const PRUNE_INTERVAL: Duration = Duration::from_secs(60 * 60);
/// Cooldown between repeated size-limit notifications for an un-truncated file.
const LIMIT_NOTIFY_COOLDOWN: Duration = Duration::from_secs(30 * 60);
/// Cap bytes read per tick so a sudden burst never causes a large RSS spike.
const MAX_READ_BYTES_PER_TICK: usize = 4 * 1024 * 1024;

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct AuditSettings {
    pub enabled: bool,
    pub retention_days: i64,
    pub ignore_ips: bool,
    pub max_log_size_mb: i64,
}

impl Default for AuditSettings {
    fn default() -> Self {
        Self {
            enabled: false,
            retention_days: DEFAULT_RETENTION_DAYS,
            ignore_ips: false,
            max_log_size_mb: DEFAULT_MAX_LOG_SIZE_MB,
        }
    }
}

pub async fn load_settings(db: &Db) -> AuditSettings {
    let enabled = db::settings::get(db, SETTING_AUDIT_ENABLED)
        .await
        .ok()
        .flatten()
        .map(|v| v == "true" || v == "1")
        .unwrap_or(false);
    let retention_days = db::settings::get(db, SETTING_AUDIT_RETENTION_DAYS)
        .await
        .ok()
        .flatten()
        .and_then(|v| v.parse::<i64>().ok())
        .unwrap_or(DEFAULT_RETENTION_DAYS)
        .clamp(MIN_RETENTION_DAYS, MAX_RETENTION_DAYS);
    let ignore_ips = db::settings::get(db, SETTING_AUDIT_IGNORE_IPS)
        .await
        .ok()
        .flatten()
        .map(|v| v == "true" || v == "1")
        .unwrap_or(false);
    let max_log_size_mb = db::settings::get(db, SETTING_AUDIT_MAX_LOG_SIZE_MB)
        .await
        .ok()
        .flatten()
        .and_then(|v| v.parse::<i64>().ok())
        .unwrap_or(DEFAULT_MAX_LOG_SIZE_MB)
        .clamp(MIN_MAX_LOG_SIZE_MB, MAX_MAX_LOG_SIZE_MB);
    AuditSettings {
        enabled,
        retention_days,
        ignore_ips,
        max_log_size_mb,
    }
}

pub async fn save_settings(db: &Db, settings: &AuditSettings) -> Result<()> {
    let retention = settings
        .retention_days
        .clamp(MIN_RETENTION_DAYS, MAX_RETENTION_DAYS);
    let max_log_size_mb = settings
        .max_log_size_mb
        .clamp(MIN_MAX_LOG_SIZE_MB, MAX_MAX_LOG_SIZE_MB);
    db::settings::set(
        db,
        SETTING_AUDIT_ENABLED,
        if settings.enabled { "true" } else { "false" },
    )
    .await?;
    db::settings::set(db, SETTING_AUDIT_RETENTION_DAYS, &retention.to_string()).await?;
    db::settings::set(
        db,
        SETTING_AUDIT_IGNORE_IPS,
        if settings.ignore_ips { "true" } else { "false" },
    )
    .await?;
    db::settings::set(
        db,
        SETTING_AUDIT_MAX_LOG_SIZE_MB,
        &max_log_size_mb.to_string(),
    )
    .await?;
    Ok(())
}

pub fn managed_access_log_path(cfg: &Config) -> PathBuf {
    cfg.panel_log_dir.join(MANAGED_ACCESS_LOG_NAME)
}

/// Inspect `extra["log"]["access"]` to see whether the admin explicitly set a
/// custom access log file path.
fn custom_access_log_path(extra: &Value) -> Option<PathBuf> {
    let raw = extra
        .get("log")
        .and_then(|log| log.get("access"))
        .and_then(Value::as_str)?
        .trim();
    if raw.is_empty() || raw.eq_ignore_ascii_case("none") {
        return None;
    }
    Some(PathBuf::from(raw))
}

/// Inject the panel-managed `log.access` path into the runtime Xray config
/// when audit is enabled and the user has not configured a custom access log.
/// Never modifies the persisted `xray_extra` setting, so turning audit off
/// cleanly restores the user's original log configuration.
pub fn apply_to_extra(extra: &mut Value, cfg: &Config, enabled: bool) {
    if !enabled {
        return;
    }
    if custom_access_log_path(extra).is_some() {
        return;
    }
    let path = managed_access_log_path(cfg);
    if let Some(parent) = path.parent() {
        if !parent.as_os_str().is_empty() {
            let _ = std::fs::create_dir_all(parent);
        }
    }
    let Some(root) = extra.as_object_mut() else {
        return;
    };
    let log = root
        .entry("log".to_string())
        .or_insert_with(|| json!({ "loglevel": "warning" }));
    if !log.is_object() {
        *log = json!({ "loglevel": "warning" });
    }
    if let Some(log_obj) = log.as_object_mut() {
        log_obj.insert("access".to_string(), json!(path.to_string_lossy()));
    }
}

/// Resolve the access log file currently watched by the audit collector,
/// together with a flag indicating whether the file is managed by the panel
/// (and thus eligible for automatic truncation).
pub async fn resolve_active_log_path(state: &AppState) -> (PathBuf, bool) {
    if let Ok(extra) = service::load_extra(state).await {
        if let Some(custom) = custom_access_log_path(&extra) {
            return (custom, false);
        }
    }
    (managed_access_log_path(&state.cfg), true)
}

pub fn spawn(state: AppState) {
    tokio::spawn(async move {
        let mut offset: u64 = 0;
        let mut cursor_fp: String = String::new();
        let mut last_path: Option<PathBuf> = None;
        let mut last_prune: Option<Instant> = None;
        let mut last_limit_notify: Option<Instant> = None;

        loop {
            let settings = load_settings(&state.db).await;
            if !settings.enabled {
                // Sleep completely idle until an admin enables audit.
                state.audit_notify.notified().await;
                continue;
            }

            let (path, managed) = resolve_active_log_path(&state).await;
            if last_path.as_ref() != Some(&path) {
                let (restored_offset, restored_fp) =
                    restore_cursor(&state.db, &path, managed).await;
                offset = restored_offset;
                cursor_fp = restored_fp;
                last_path = Some(path.clone());
                last_limit_notify = None;
            }

            let ignore_ips = settings.ignore_ips;
            let max_log_bytes = (settings.max_log_size_mb as u64) * 1024 * 1024;
            let read_path = path.clone();
            let current_offset = offset;
            let current_fp = cursor_fp.clone();
            let batch_result = tokio::task::spawn_blocking(move || {
                read_and_aggregate(
                    &read_path,
                    current_offset,
                    &current_fp,
                    managed,
                    ignore_ips,
                    max_log_bytes,
                )
            })
            .await;

            match batch_result {
                Ok(Ok(outcome)) => {
                    let cursor_changed =
                        outcome.next_offset != offset || outcome.next_fp != cursor_fp;
                    if !outcome.domain_rows.is_empty() || !outcome.ip_rows.is_empty() {
                        match db::audit::upsert_batch(
                            &state.db,
                            &outcome.domain_rows,
                            &outcome.ip_rows,
                        )
                        .await
                        {
                            Ok(()) => {
                                offset = outcome.next_offset;
                                cursor_fp = outcome.next_fp;
                                save_cursor(&state.db, &path, offset, &cursor_fp).await;
                            }
                            Err(err) => {
                                tracing::warn!(error = %err, "audit batch upsert failed");
                            }
                        }
                    } else if cursor_changed {
                        offset = outcome.next_offset;
                        cursor_fp = outcome.next_fp;
                        save_cursor(&state.db, &path, offset, &cursor_fp).await;
                    }

                    if outcome.limit_reached {
                        let should_notify = outcome.truncated
                            || last_limit_notify
                                .map(|t| t.elapsed() >= LIMIT_NOTIFY_COOLDOWN)
                                .unwrap_or(true);
                        if should_notify {
                            notify::spawn_audit_log_limit(
                                state.clone(),
                                path.display().to_string(),
                                outcome.observed_file_len,
                                max_log_bytes,
                                outcome.truncated,
                            );
                            last_limit_notify = Some(Instant::now());
                        }
                    } else {
                        last_limit_notify = None;
                    }
                }
                Ok(Err(err)) => {
                    tracing::debug!(error = %err, path = %path.display(), "audit log read skipped");
                }
                Err(err) => {
                    tracing::warn!(error = %err, "audit reader task failed");
                }
            }

            let should_prune = last_prune
                .map(|t| t.elapsed() >= PRUNE_INTERVAL)
                .unwrap_or(true);
            if should_prune {
                let cutoff = cutoff_day(settings.retention_days);
                if let Err(err) = db::audit::prune_before(&state.db, &cutoff).await {
                    tracing::warn!(error = %err, "audit prune failed");
                }
                last_prune = Some(Instant::now());
            }

            tokio::select! {
                _ = tokio::time::sleep(POLL_INTERVAL) => {}
                _ = state.audit_notify.notified() => {}
            }
        }
    });
}

async fn restore_cursor(db: &Db, path: &Path, managed: bool) -> (u64, String) {
    let saved_path = db::settings::get(db, SETTING_CURSOR_PATH)
        .await
        .ok()
        .flatten();
    let saved_offset = db::settings::get(db, SETTING_CURSOR_OFFSET)
        .await
        .ok()
        .flatten()
        .and_then(|v| v.parse::<u64>().ok());
    let saved_fp = db::settings::get(db, SETTING_CURSOR_FP)
        .await
        .ok()
        .flatten()
        .unwrap_or_default();

    let path_str = path.to_string_lossy();
    if saved_path.as_deref() == Some(path_str.as_ref()) {
        if let Some(off) = saved_offset {
            if let Ok(meta) = std::fs::metadata(path) {
                let live_fp = file_head_fingerprint(path).unwrap_or_default();
                if meta.len() >= off && (saved_fp.is_empty() || saved_fp == live_fp) {
                    return (off, live_fp);
                }
            }
        }
    }

    // No valid persisted cursor: for the panel-managed file read from 0 so
    // initial lines written right after Xray started are captured; for a
    // pre-existing user custom log start from EOF to avoid ingesting old history.
    let initial_offset = if managed {
        0
    } else {
        std::fs::metadata(path).map(|m| m.len()).unwrap_or(0)
    };
    let live_fp = file_head_fingerprint(path).unwrap_or_default();
    (initial_offset, live_fp)
}

async fn save_cursor(db: &Db, path: &Path, offset: u64, fp: &str) {
    let path_str = path.to_string_lossy().to_string();
    let off_str = offset.to_string();
    let _ = db::settings::set_many(
        db,
        &[
            (SETTING_CURSOR_PATH.to_string(), path_str),
            (SETTING_CURSOR_OFFSET.to_string(), off_str),
            (SETTING_CURSOR_FP.to_string(), fp.to_string()),
        ],
    )
    .await;
}

fn file_head_fingerprint(path: &Path) -> std::io::Result<String> {
    let mut file = OpenOptions::new().read(true).open(path)?;
    let mut buf = [0u8; CURSOR_FP_BYTES];
    let n = file.read(&mut buf)?;
    if n == 0 {
        return Ok(String::new());
    }
    let digest = Sha256::digest(&buf[..n]);
    Ok(hex::encode(digest))
}

fn cutoff_day(retention_days: i64) -> String {
    let keep = retention_days.clamp(MIN_RETENTION_DAYS, MAX_RETENTION_DAYS);
    let cutoff = Local::now() - chrono::Duration::days(keep - 1);
    cutoff.format("%Y-%m-%d").to_string()
}

struct ReadBatchOutcome {
    next_offset: u64,
    next_fp: String,
    domain_rows: Vec<AuditHitBatchRow>,
    ip_rows: Vec<AuditClientIpBatchRow>,
    observed_file_len: u64,
    limit_reached: bool,
    truncated: bool,
}

fn read_and_aggregate(
    path: &Path,
    mut offset: u64,
    expected_fp: &str,
    managed: bool,
    ignore_ips: bool,
    max_log_bytes: u64,
) -> Result<ReadBatchOutcome> {
    let meta = match std::fs::metadata(path) {
        Ok(m) => m,
        Err(_) => {
            return Ok(ReadBatchOutcome {
                next_offset: 0,
                next_fp: String::new(),
                domain_rows: Vec::new(),
                ip_rows: Vec::new(),
                observed_file_len: 0,
                limit_reached: false,
                truncated: false,
            })
        }
    };
    let file_len = meta.len();
    let limit_reached = max_log_bytes > 0 && file_len >= max_log_bytes;
    let mut live_fp = file_head_fingerprint(path).unwrap_or_default();
    if file_len < offset
        || (!expected_fp.is_empty() && !live_fp.is_empty() && expected_fp != live_fp)
    {
        // File was rotated, truncated, or replaced externally.
        offset = 0;
    }
    if file_len == offset {
        let mut truncated = false;
        if managed && limit_reached && truncate_log(path).is_ok() {
            offset = 0;
            live_fp.clear();
            truncated = true;
        }
        return Ok(ReadBatchOutcome {
            next_offset: offset,
            next_fp: live_fp,
            domain_rows: Vec::new(),
            ip_rows: Vec::new(),
            observed_file_len: file_len,
            limit_reached,
            truncated,
        });
    }

    let mut file = OpenOptions::new().read(true).open(path)?;
    file.seek(SeekFrom::Start(offset))?;
    let mut reader = BufReader::new(file);

    struct AggValue {
        root_domain: String,
        is_ip: bool,
        hits: i64,
        last_seen: i64,
        last_client_ip: String,
    }
    struct IpAggValue {
        hits: i64,
        last_seen: i64,
    }
    let mut agg: HashMap<(String, String, String), AggValue> = HashMap::new();
    let mut ip_agg: HashMap<(String, String, String), IpAggValue> = HashMap::new();
    let mut bytes_read: usize = 0;
    let mut line = String::new();

    while bytes_read < MAX_READ_BYTES_PER_TICK {
        line.clear();
        let n = reader.read_line(&mut line)?;
        if n == 0 {
            break;
        }
        // Only consume complete lines; if Xray is mid-write, leave the partial
        // tail for the next tick.
        if !line.ends_with('\n') {
            break;
        }
        offset += n as u64;
        bytes_read += n;

        if let Some(parsed) = parse_access_line(&line) {
            if !parsed.client_ip.is_empty() {
                let ip_key = (
                    parsed.day.clone(),
                    parsed.email.clone(),
                    parsed.client_ip.clone(),
                );
                let ip_entry = ip_agg.entry(ip_key).or_insert_with(|| IpAggValue {
                    hits: 0,
                    last_seen: parsed.ts,
                });
                ip_entry.hits += 1;
                if parsed.ts > ip_entry.last_seen {
                    ip_entry.last_seen = parsed.ts;
                }
            }

            if ignore_ips && parsed.is_ip {
                continue;
            }
            let key = (parsed.day, parsed.email, parsed.host);
            let entry = agg.entry(key).or_insert_with(|| AggValue {
                root_domain: parsed.root_domain,
                is_ip: parsed.is_ip,
                hits: 0,
                last_seen: parsed.ts,
                last_client_ip: parsed.client_ip.clone(),
            });
            entry.hits += 1;
            if parsed.ts >= entry.last_seen {
                entry.last_seen = parsed.ts;
                if !parsed.client_ip.is_empty() {
                    entry.last_client_ip = parsed.client_ip;
                }
            }
        }
    }

    // Reclaim disk space once we've caught up to EOF on a large managed log.
    let mut truncated = false;
    if managed && offset >= file_len && limit_reached {
        drop(reader);
        if truncate_log(path).is_ok() {
            offset = 0;
            live_fp.clear();
            truncated = true;
        }
    }

    let domain_rows: Vec<AuditHitBatchRow> = agg
        .into_iter()
        .map(|((day, email, host), val)| AuditHitBatchRow {
            day,
            email,
            host,
            root_domain: val.root_domain,
            is_ip: val.is_ip,
            hits: val.hits,
            last_seen: val.last_seen,
            last_client_ip: val.last_client_ip,
        })
        .collect();

    let ip_rows: Vec<AuditClientIpBatchRow> = ip_agg
        .into_iter()
        .map(|((day, email, client_ip), val)| AuditClientIpBatchRow {
            day,
            email,
            client_ip,
            hits: val.hits,
            last_seen: val.last_seen,
        })
        .collect();

    Ok(ReadBatchOutcome {
        next_offset: offset,
        next_fp: live_fp,
        domain_rows,
        ip_rows,
        observed_file_len: file_len,
        limit_reached,
        truncated,
    })
}

fn truncate_log(path: &Path) -> std::io::Result<()> {
    let file = OpenOptions::new().write(true).open(path)?;
    file.set_len(0)
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ParsedAccessLine {
    pub day: String,
    pub ts: i64,
    pub email: String,
    pub client_ip: String,
    pub host: String,
    pub root_domain: String,
    pub is_ip: bool,
}

/// Parse a single Xray access log line.
///
/// Typical format:
/// `2026/12/20 09:49:50.123456 from 1.2.3.4:54321 accepted tcp:www.google.com:443 [vless-in -> direct] email: 12:alice@example.com`
pub fn parse_access_line(line: &str) -> Option<ParsedAccessLine> {
    let trimmed = line.trim();
    if trimmed.is_empty() {
        return None;
    }

    // Only count accepted connections.
    let accepted_idx = trimmed.find(" accepted ")?;
    let before_accepted = &trimmed[..accepted_idx];
    let client_ip = extract_client_ip(before_accepted).unwrap_or_default();

    let after_accepted = &trimmed[accepted_idx + " accepted ".len()..];
    let target_token = after_accepted.split_whitespace().next()?;

    // Require a client email marker so internal/API/unattributed connections are ignored.
    let email_idx = after_accepted.rfind("email:")?;
    let raw_email = after_accepted[email_idx + "email:".len()..].trim();
    if raw_email.is_empty() {
        return None;
    }
    let email = match split_stat_email(raw_email) {
        Some((_, user_email)) => user_email.to_string(),
        None => raw_email.to_string(),
    };

    let host = normalize_target_host(target_token)?;
    if is_ignored_host(&host) {
        return None;
    }

    let (is_ip, root_domain) = classify_host(&host);
    let (day, ts) = parse_timestamp(trimmed).unwrap_or_else(|| {
        let current = Local::now();
        (current.format("%Y-%m-%d").to_string(), now())
    });

    Some(ParsedAccessLine {
        day,
        ts,
        email,
        client_ip,
        host,
        root_domain,
        is_ip,
    })
}

fn extract_client_ip(before_accepted: &str) -> Option<String> {
    let from_idx = before_accepted.rfind(" from ")?;
    let token = before_accepted[from_idx + " from ".len()..]
        .split_whitespace()
        .next()?;
    let ip = normalize_target_host(token)?;
    ip.parse::<IpAddr>().ok().map(|addr| addr.to_string())
}

fn parse_timestamp(line: &str) -> Option<(String, i64)> {
    if line.len() < 19 {
        return None;
    }
    let prefix = line.get(..19)?;
    let naive = NaiveDateTime::parse_from_str(prefix, "%Y/%m/%d %H:%M:%S").ok()?;
    let day = naive.format("%Y-%m-%d").to_string();
    let ts = Local
        .from_local_datetime(&naive)
        .earliest()
        .map(|dt| dt.timestamp())
        .unwrap_or_else(now);
    Some((day, ts))
}

fn normalize_target_host(token: &str) -> Option<String> {
    let mut s = token.trim();
    if s.is_empty() {
        return None;
    }
    for prefix in ["tcp:", "udp:", "unix:", "//"] {
        if let Some(rest) = s.strip_prefix(prefix) {
            s = rest;
        }
    }
    if s.is_empty() {
        return None;
    }

    // Handle bracketed IPv6: `[2606:4700::1]:443` or `[2606:4700::1]`
    let host = if let Some(rest) = s.strip_prefix('[') {
        let end = rest.find(']')?;
        &rest[..end]
    } else if let Some((h, port)) = s.rsplit_once(':') {
        // Only strip `:port` if the suffix is numeric and the left side is not
        // an unbracketed IPv6 address (which contains another `:`).
        if !h.contains(':') && !port.is_empty() && port.bytes().all(|b| b.is_ascii_digit()) {
            h
        } else {
            s
        }
    } else {
        s
    };

    let host = host.trim().trim_end_matches('.').to_ascii_lowercase();
    if host.is_empty() || host.len() > 253 {
        return None;
    }
    Some(host)
}

fn is_ignored_host(host: &str) -> bool {
    matches!(host, "localhost" | "127.0.0.1" | "::1" | "0.0.0.0")
}

fn classify_host(host: &str) -> (bool, String) {
    if host.parse::<IpAddr>().is_ok() {
        return (true, String::new());
    }
    (false, extract_root_domain(host))
}

/// Extract registrable root domain (eTLD+1) using a compact built-in table of
/// common multi-level public suffixes to avoid any extra crate or memory overhead.
pub fn extract_root_domain(host: &str) -> String {
    let host = host.trim().trim_end_matches('.').to_ascii_lowercase();
    let parts: Vec<&str> = host.split('.').filter(|p| !p.is_empty()).collect();
    if parts.len() <= 2 {
        return host;
    }

    let last_two = format!("{}.{}", parts[parts.len() - 2], parts[parts.len() - 1]);
    if is_multi_level_suffix(&last_two) && parts.len() >= 3 {
        return format!(
            "{}.{}.{}",
            parts[parts.len() - 3],
            parts[parts.len() - 2],
            parts[parts.len() - 1]
        );
    }

    last_two
}

fn is_multi_level_suffix(suffix: &str) -> bool {
    matches!(
        suffix,
        "co.uk"
            | "org.uk"
            | "ac.uk"
            | "gov.uk"
            | "me.uk"
            | "net.uk"
            | "com.cn"
            | "net.cn"
            | "org.cn"
            | "gov.cn"
            | "edu.cn"
            | "com.hk"
            | "org.hk"
            | "edu.hk"
            | "gov.hk"
            | "net.hk"
            | "com.tw"
            | "org.tw"
            | "edu.tw"
            | "gov.tw"
            | "net.tw"
            | "com.au"
            | "net.au"
            | "org.au"
            | "edu.au"
            | "gov.au"
            | "co.jp"
            | "ne.jp"
            | "or.jp"
            | "ac.jp"
            | "go.jp"
            | "co.kr"
            | "or.kr"
            | "ne.kr"
            | "go.kr"
            | "com.sg"
            | "org.sg"
            | "edu.sg"
            | "gov.sg"
            | "com.br"
            | "net.br"
            | "org.br"
            | "gov.br"
            | "com.mx"
            | "org.mx"
            | "gob.mx"
            | "co.in"
            | "net.in"
            | "org.in"
            | "gov.in"
            | "co.nz"
            | "net.nz"
            | "org.nz"
            | "govt.nz"
            | "co.za"
            | "org.za"
            | "gov.za"
            | "com.tr"
            | "org.tr"
            | "gov.tr"
            | "com.ar"
            | "com.my"
            | "com.vn"
            | "com.ph"
            | "com.ua"
            | "co.id"
            | "or.id"
            | "ac.id"
            | "web.id"
            | "go.id"
            | "co.th"
            | "in.th"
            | "ac.th"
            | "or.th"
            | "com.ru"
            | "com.pl"
            | "net.pl"
            | "org.pl"
            | "co.il"
            | "org.il"
            | "com.co"
            | "com.pe"
            | "com.ve"
            | "com.eg"
            | "com.sa"
            | "com.ng"
            | "com.pk"
            | "com.bd"
            | "co.ke"
            | "com.kz"
            | "com.ec"
            | "com.uy"
            | "com.py"
            | "com.bo"
            | "com.do"
            | "com.gt"
            | "com.cr"
            | "com.pa"
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_standard_tcp_domain_line() {
        let line = "2026/12/20 09:49:50.123456 from 1.2.3.4:54321 accepted tcp:API.GitHub.COM:443 [vless-in -> direct] email: 12:alice@example.com";
        let parsed = parse_access_line(line).expect("should parse");
        assert_eq!(parsed.day, "2026-12-20");
        assert_eq!(parsed.email, "alice@example.com");
        assert_eq!(parsed.client_ip, "1.2.3.4");
        assert_eq!(parsed.host, "api.github.com");
        assert_eq!(parsed.root_domain, "github.com");
        assert!(!parsed.is_ip);
    }

    #[test]
    fn parses_ipv4_and_ipv6_targets() {
        let v4 = "2026/12/20 10:00:00 from tcp:1.2.3.4:5555 accepted udp:8.8.8.8:53 [in -> direct] email: 3:bob";
        let p4 = parse_access_line(v4).expect("ipv4");
        assert_eq!(p4.email, "bob");
        assert_eq!(p4.client_ip, "1.2.3.4");
        assert_eq!(p4.host, "8.8.8.8");
        assert_eq!(p4.root_domain, "");
        assert!(p4.is_ip);

        let v6 = "2026/12/20 10:00:01 from [240e:1234::1]:5555 accepted tcp:[2606:4700::1]:443 [in -> direct] email: bob";
        let p6 = parse_access_line(v6).expect("ipv6");
        assert_eq!(p6.email, "bob");
        assert_eq!(p6.client_ip, "240e:1234::1");
        assert_eq!(p6.host, "2606:4700::1");
        assert!(p6.is_ip);
    }

    #[test]
    fn skips_rejected_loopback_and_missing_email() {
        assert!(parse_access_line(
            "2026/12/20 09:49:50 from 1.2.3.4:1 rejected proxy/vless: invalid user"
        )
        .is_none());
        assert!(parse_access_line(
            "2026/12/20 09:49:50 from 127.0.0.1:1234 accepted tcp:127.0.0.1:10085 [api -> api] email: 1:alice"
        )
        .is_none());
        assert!(parse_access_line(
            "2026/12/20 09:49:50 from 1.2.3.4:1234 accepted tcp:example.com:443 [in -> direct]"
        )
        .is_none());
    }

    #[test]
    fn extracts_root_domains_with_multi_level_suffixes() {
        assert_eq!(extract_root_domain("www.bbc.co.uk"), "bbc.co.uk");
        assert_eq!(extract_root_domain("a.b.sina.com.cn"), "sina.com.cn");
        assert_eq!(extract_root_domain("sub.example.org"), "example.org");
        assert_eq!(extract_root_domain("example.com"), "example.com");
    }
}
