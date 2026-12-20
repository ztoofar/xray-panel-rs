use axum::{
    extract::{Query, State},
    Json,
};
use chrono::Local;
use serde::Deserialize;
use serde_json::{json, Value};

use crate::{
    audit::{self, AuditSettings, MAX_RETENTION_DAYS, MIN_RETENTION_DAYS},
    db::{self, audit::AuditFilter},
    error::{AppError, AppResult},
    service,
    state::AppState,
};

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct UpdateAuditSettingsBody {
    pub enabled: Option<bool>,
    pub retention_days: Option<i64>,
    pub ignore_ips: Option<bool>,
}

#[derive(Debug, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct AuditQuery {
    /// Preset range: `1`, `7`, `30`, `all` (or `0` for all).
    pub days: Option<String>,
    pub from: Option<String>,
    pub to: Option<String>,
    /// `root` (default) or `host`.
    pub group_by: Option<String>,
    pub include_ip: Option<bool>,
    pub email: Option<String>,
    pub q: Option<String>,
    pub page: Option<i64>,
    pub page_size: Option<i64>,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DomainClientsQuery {
    pub domain: String,
    pub days: Option<String>,
    pub from: Option<String>,
    pub to: Option<String>,
    pub group_by: Option<String>,
    pub include_ip: Option<bool>,
    pub page: Option<i64>,
    pub page_size: Option<i64>,
}

#[derive(Debug, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct ClearAuditBody {
    pub email: Option<String>,
}

pub async fn get_settings(State(state): State<AppState>) -> AppResult<Json<Value>> {
    Ok(Json(build_settings_payload(&state).await?))
}

pub async fn update_settings(
    State(state): State<AppState>,
    Json(body): Json<UpdateAuditSettingsBody>,
) -> AppResult<Json<Value>> {
    let current = audit::load_settings(&state.db).await;
    let next_enabled = body.enabled.unwrap_or(current.enabled);
    let next_retention = body.retention_days.unwrap_or(current.retention_days);
    if !(MIN_RETENTION_DAYS..=MAX_RETENTION_DAYS).contains(&next_retention) {
        return Err(AppError::BadRequest(format!(
            "数据保留天数必须为 {MIN_RETENTION_DAYS}-{MAX_RETENTION_DAYS} 天"
        )));
    }
    let next_ignore_ips = body.ignore_ips.unwrap_or(current.ignore_ips);

    let next = AuditSettings {
        enabled: next_enabled,
        retention_days: next_retention,
        ignore_ips: next_ignore_ips,
    };
    audit::save_settings(&state.db, &next).await?;
    state.audit_notify.notify_one();

    if current.enabled != next.enabled {
        if let Err(err) = service::apply(&state).await {
            return Err(AppError::Apply(format!(
                "审计设置已保存，但应用 Xray 配置失败：{err}"
            )));
        }
    }

    Ok(Json(build_settings_payload(&state).await?))
}

pub async fn summary(
    State(state): State<AppState>,
    Query(query): Query<AuditQuery>,
) -> AppResult<Json<Value>> {
    let filter = build_filter(
        query.days.as_deref(),
        query.from.as_deref(),
        query.to.as_deref(),
        query.group_by.as_deref(),
        query.include_ip.unwrap_or(false),
        query.email.as_deref(),
        query.q.as_deref(),
    );

    let page = query.page.unwrap_or(1).max(1);
    let page_size = query.page_size.unwrap_or(50).clamp(1, 200);
    let offset = (page - 1) * page_size;

    let totals = db::audit::totals(&state.db, &filter).await?;
    let (domain_total, domains) =
        db::audit::top_domains(&state.db, &filter, offset, page_size).await?;

    // For top clients, keep the date/ip/query/groupBy filters, but do not
    // restrict by `email` so the sidebar/tab still shows all active clients
    // unless the caller explicitly wants a single-client view.
    let mut client_filter = filter.clone();
    client_filter.email = None;
    let clients = db::audit::top_clients(&state.db, &client_filter, 100).await?;

    Ok(Json(json!({
        "totals": totals,
        "domains": {
            "total": domain_total,
            "page": page,
            "pageSize": page_size,
            "items": domains,
        },
        "clients": clients,
    })))
}

pub async fn domain_clients(
    State(state): State<AppState>,
    Query(query): Query<DomainClientsQuery>,
) -> AppResult<Json<Value>> {
    let domain = query.domain.trim().to_ascii_lowercase();
    if domain.is_empty() {
        return Err(AppError::BadRequest("domain 不能为空".into()));
    }
    let filter = build_filter(
        query.days.as_deref(),
        query.from.as_deref(),
        query.to.as_deref(),
        query.group_by.as_deref(),
        query.include_ip.unwrap_or(true),
        None,
        None,
    );
    let page = query.page.unwrap_or(1).max(1);
    let page_size = query.page_size.unwrap_or(50).clamp(1, 200);
    let offset = (page - 1) * page_size;

    let (total, items) =
        db::audit::domain_clients(&state.db, &domain, &filter, offset, page_size).await?;

    Ok(Json(json!({
        "domain": domain,
        "total": total,
        "page": page,
        "pageSize": page_size,
        "items": items,
    })))
}

pub async fn clear(
    State(state): State<AppState>,
    Json(body): Json<ClearAuditBody>,
) -> AppResult<Json<Value>> {
    let deleted = db::audit::clear(&state.db, body.email.as_deref()).await?;
    Ok(Json(json!({
        "deleted": deleted,
    })))
}

async fn build_settings_payload(state: &AppState) -> AppResult<Value> {
    let settings = audit::load_settings(&state.db).await;
    let (log_path, managed) = audit::resolve_active_log_path(state).await;
    let log_size_bytes = std::fs::metadata(&log_path).map(|m| m.len()).unwrap_or(0);

    let enabled_inbounds = db::inbounds::list_enabled(&state.db).await?;
    let sniffing_disabled_inbounds: Vec<Value> = enabled_inbounds
        .iter()
        .filter(|inbound| {
            !inbound
                .sniffing
                .0
                .get("enabled")
                .and_then(Value::as_bool)
                .unwrap_or(false)
        })
        .map(|inbound| {
            json!({
                "id": inbound.id,
                "remark": inbound.remark,
                "tag": inbound.tag,
                "protocol": inbound.protocol,
            })
        })
        .collect();

    Ok(json!({
        "enabled": settings.enabled,
        "retentionDays": settings.retention_days,
        "ignoreIps": settings.ignore_ips,
        "logPath": log_path.display().to_string(),
        "logManaged": managed,
        "logSizeBytes": log_size_bytes,
        "sniffingDisabledInbounds": sniffing_disabled_inbounds,
    }))
}

fn build_filter(
    days: Option<&str>,
    from: Option<&str>,
    to: Option<&str>,
    group_by: Option<&str>,
    include_ip: bool,
    email: Option<&str>,
    q: Option<&str>,
) -> AuditFilter {
    let (from_day, to_day) = resolve_date_range(days, from, to);
    let group_by_root = !matches!(group_by, Some("host"));
    let email = email
        .map(str::trim)
        .filter(|v| !v.is_empty())
        .map(str::to_string);
    let query = q
        .map(str::trim)
        .filter(|v| !v.is_empty())
        .map(str::to_string);

    AuditFilter {
        from_day,
        to_day,
        email,
        query,
        include_ip,
        group_by_root,
    }
}

fn resolve_date_range(
    days: Option<&str>,
    from: Option<&str>,
    to: Option<&str>,
) -> (Option<String>, Option<String>) {
    let clean_day = |raw: Option<&str>| -> Option<String> {
        let s = raw?.trim();
        if s.len() == 10 && s.as_bytes()[4] == b'-' && s.as_bytes()[7] == b'-' {
            Some(s.to_string())
        } else {
            None
        }
    };

    let explicit_from = clean_day(from);
    let explicit_to = clean_day(to);
    if explicit_from.is_some() || explicit_to.is_some() {
        return (explicit_from, explicit_to);
    }

    match days.map(str::trim) {
        Some("all") | Some("0") => (None, None),
        Some(raw) => {
            if let Ok(n) = raw.parse::<i64>() {
                let clamped = n.clamp(1, MAX_RETENTION_DAYS);
                let today = Local::now();
                let start = today - chrono::Duration::days(clamped - 1);
                (
                    Some(start.format("%Y-%m-%d").to_string()),
                    Some(today.format("%Y-%m-%d").to_string()),
                )
            } else {
                (None, None)
            }
        }
        None => {
            // Default to last 7 days.
            let today = Local::now();
            let start = today - chrono::Duration::days(6);
            (
                Some(start.format("%Y-%m-%d").to_string()),
                Some(today.format("%Y-%m-%d").to_string()),
            )
        }
    }
}
