use std::collections::{BTreeSet, HashMap};

use axum::{
    extract::{Query, Request, State},
    Json,
};
use serde::Deserialize;
use serde_json::{json, Map, Value};

use super::{fail, ok, ok_msg, read_params};
use crate::{db, error::AppResult, service, state::AppState};

#[derive(Debug, Deserialize, Default)]
pub struct OutboundTrafficQuery {
    pub month: Option<String>,
}

pub async fn xray_outbounds_traffic(
    State(state): State<AppState>,
    Query(query): Query<OutboundTrafficQuery>,
) -> AppResult<Json<Value>> {
    let current_month = crate::traffic::month_key(db::models::now());
    let requested = query
        .month
        .as_deref()
        .map(str::trim)
        .filter(|value| !value.is_empty());
    let rows = db::outbounds::list_traffic(&state.db).await?;

    if let Some(month) = requested.filter(|m| *m != current_month) {
        let monthly = db::outbounds::list_traffic_for_month(&state.db, month).await?;
        let by_tag: HashMap<String, db::models::OutboundTraffic> =
            rows.into_iter().map(|row| (row.tag.clone(), row)).collect();
        let tags: BTreeSet<String> = by_tag.keys().chain(monthly.keys()).cloned().collect();
        let items = tags
            .into_iter()
            .map(|tag| {
                let (up, down) = monthly.get(&tag).copied().unwrap_or((0, 0));
                let meta = by_tag.get(&tag);
                json!({
                    "tag": tag,
                    "up": up,
                    "down": down,
                    "total": meta.map(|m| m.total).unwrap_or(0),
                    "enabled": meta.map(|m| m.enabled).unwrap_or(true),
                })
            })
            .collect();
        return Ok(ok(Value::Array(items)));
    }

    Ok(ok(Value::Array(
        rows.into_iter()
            .map(|row| {
                let rolled = !row.reset_month.is_empty() && row.reset_month != current_month;
                json!({
                    "tag": row.tag,
                    "up": if rolled { 0 } else { row.up },
                    "down": if rolled { 0 } else { row.down },
                    "total": row.total,
                    "enabled": row.enabled,
                })
            })
            .collect(),
    )))
}

pub async fn xray_outbound_traffic_months(State(state): State<AppState>) -> AppResult<Json<Value>> {
    let current_month = crate::traffic::month_key(db::models::now());
    let mut months = db::outbounds::list_months(&state.db).await?;
    if !months.iter().any(|month| month == &current_month) {
        months.insert(0, current_month.clone());
    }
    Ok(ok(json!({
        "currentMonth": current_month,
        "months": months,
    })))
}

pub async fn xray_outbound_traffic_monthly(
    State(state): State<AppState>,
    req: Request,
) -> AppResult<Json<Value>> {
    let params = read_params(req).await?;
    let tag = params.get("tag").map(|v| v.trim()).unwrap_or("");
    if tag.is_empty() {
        return Ok(fail("缺少出站标签"));
    }
    let current_month = crate::traffic::month_key(db::models::now());
    let current_row = db::outbounds::get(&state.db, tag).await?;
    let (cur_up, cur_down) = match current_row {
        Some(row) if row.reset_month.is_empty() || row.reset_month == current_month => {
            (row.up, row.down)
        }
        _ => (0, 0),
    };
    let mut months = db::outbounds::monthly_for_tag(&state.db, tag).await?;
    if let Some(entry) = months.iter_mut().find(|entry| entry.month == current_month) {
        entry.up = entry.up.max(cur_up);
        entry.down = entry.down.max(cur_down);
    } else {
        months.insert(
            0,
            db::outbounds::OutboundMonthlyTraffic {
                month: current_month.clone(),
                up: cur_up,
                down: cur_down,
            },
        );
    }
    let items: Vec<Value> = months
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
        "months": items,
    })))
}

pub async fn xray_default_config() -> Json<Value> {
    ok(Value::String(
        crate::xray::config::DEFAULT_EXTRA_JSON.to_string(),
    ))
}

pub async fn xray_config(State(state): State<AppState>) -> AppResult<Json<Value>> {
    let mut config = service::config_value(&state)
        .await
        .map_err(crate::error::AppError::Internal)?;
    let inbound_tags = config
        .get("inbounds")
        .and_then(Value::as_array)
        .map(|items| {
            items
                .iter()
                .filter_map(|item| item.get("tag").and_then(Value::as_str))
                .filter(|tag| *tag != crate::xray::config::API_TAG)
                .map(str::to_string)
                .collect::<Vec<_>>()
        })
        .unwrap_or_default();
    if let Some(object) = config.as_object_mut() {
        object.remove("inbounds");
        object.remove("api");
        object.remove("stats");
    }
    let test_url = crate::api::outbound_test::configured_test_url(&state).await;
    // Subscription outbounds are injected at runtime, not into the editable
    // template; the outbounds tab shows this read-only copy.
    let (subscription_outbounds, subscription_tags) =
        match crate::outbound_subs::active_outbounds(&state).await {
            Ok(outbounds) => {
                let tags = outbounds
                    .iter()
                    .filter_map(|outbound| outbound.get("tag").and_then(Value::as_str))
                    .map(str::to_string)
                    .collect::<Vec<_>>();
                (Value::Array(outbounds), json!(tags))
            }
            Err(err) => {
                tracing::warn!(error = %err, "read outbound subscriptions failed");
                (Value::Array(Vec::new()), json!([]))
            }
        };
    let payload = json!({
        "xraySetting": config,
        "inboundTags": inbound_tags,
        "clientReverseTags": [],
        "outboundTestUrl": test_url,
        "subscriptionOutbounds": subscription_outbounds,
        "subscriptionOutboundTags": subscription_tags,
        "geodataSources": crate::updates::standard_geodata_sources(),
    });
    let text = serde_json::to_string(&payload)
        .map_err(|err| crate::error::AppError::Internal(err.into()))?;
    Ok(ok(Value::String(text)))
}

const PANEL_OWNED_XRAY_KEYS: [&str; 3] = ["inbounds", "api", "stats"];

// Save the whole editable template like 3x-ui does. Only the blocks the
// panel generates are excluded; policy/metrics/observatory/... round-trip.
pub(super) fn editable_extra_from_setting(parsed: &Value) -> Value {
    let mut extra = Map::new();
    if let Some(object) = parsed.as_object() {
        for (key, value) in object {
            if value.is_null() || PANEL_OWNED_XRAY_KEYS.contains(&key.as_str()) {
                continue;
            }
            extra.insert(key.clone(), value.clone());
        }
    }
    Value::Object(extra)
}

pub async fn xray_balancer_status(State(state): State<AppState>, req: Request) -> Json<Value> {
    let params = match read_params(req).await {
        Ok(params) => params,
        Err(err) => return fail(err.to_string()),
    };
    let tags: Vec<String> = params
        .get("tags")
        .map(|raw| {
            raw.split(',')
                .map(str::trim)
                .filter(|tag| !tag.is_empty())
                .map(str::to_string)
                .collect()
        })
        .unwrap_or_default();
    if tags.is_empty() {
        return ok(json!({}));
    }
    let url = state.cfg.xray_api_url();
    match crate::xray::router::balancer_status(&url, &tags).await {
        Ok(statuses) => {
            let mut by_tag = Map::new();
            for status in statuses {
                by_tag.insert(
                    status.tag.clone(),
                    serde_json::to_value(status).unwrap_or(Value::Null),
                );
            }
            ok(Value::Object(by_tag))
        }
        Err(err) => {
            tracing::debug!(error = %err, "balancer status unavailable");
            // A stopped core or one without RoutingService is not an error the
            // UI needs to shout about; report every balancer as not running.
            let mut by_tag = Map::new();
            for tag in tags {
                by_tag.insert(
                    tag.clone(),
                    json!({ "tag": tag, "running": false, "override": "", "selected": [] }),
                );
            }
            ok(Value::Object(by_tag))
        }
    }
}

pub async fn xray_balancer_override(State(state): State<AppState>, req: Request) -> Json<Value> {
    let params = match read_params(req).await {
        Ok(params) => params,
        Err(err) => return fail(err.to_string()),
    };
    let tag = params.get("tag").map(|value| value.trim()).unwrap_or("");
    if tag.is_empty() {
        return fail("缺少标签");
    }
    let target = params.get("target").map(|value| value.trim()).unwrap_or("");
    match crate::xray::router::override_balancer(&state.cfg.xray_api_url(), tag, target).await {
        Ok(()) => {
            let msg = if target.is_empty() {
                format!("已清除负载均衡「{tag}」手动指定")
            } else {
                format!("已将负载均衡「{tag}」切换至「{target}」")
            };
            ok_msg(msg, Value::Null)
        }
        Err(err) => fail(format!("切换负载均衡目标失败：{err:#}")),
    }
}

pub async fn xray_update(State(state): State<AppState>, req: Request) -> AppResult<Json<Value>> {
    let params = read_params(req).await?;
    let Some(raw) = params.get("xraySetting") else {
        return Ok(fail("缺少 xraySetting 参数"));
    };
    let parsed: Value = match serde_json::from_str(raw) {
        Ok(value) => value,
        Err(err) => return Ok(fail(format!("xraySetting JSON 无效：{err}"))),
    };
    if !parsed.is_object() {
        return Ok(fail("xraySetting 必须为 JSON 对象"));
    }
    let mut extra = editable_extra_from_setting(&parsed);
    crate::xray::config::normalize_extra_outbounds(&mut extra);
    if let Some(url) = params.get("outboundTestUrl") {
        let normalized = match crate::api::outbound_test::normalize_test_url(url) {
            Ok(url) => url,
            Err(err) => return Ok(fail(err)),
        };
        db::settings::set(
            &state.db,
            crate::api::outbound_test::TEST_URL_KEY,
            &normalized,
        )
        .await?;
    }
    service::test_extra(&state, &extra)
        .await
        .map_err(|err| crate::error::AppError::BadRequest(format!("Xray 配置校验失败：{err}")))?;
    let serialized = serde_json::to_string(&extra)
        .map_err(|err| crate::error::AppError::BadRequest(format!("序列化模板失败：{err}")))?;
    db::settings::set(&state.db, "xray_extra", &serialized).await?;
    let mut tags = crate::api::xray_settings::tags_of(&extra, "outbounds");
    // Subscription outbounds have traffic counters and routing rules too, and
    // they are intentionally absent from the template being saved here.
    tags.extend(crate::outbound_subs::active_tags(&state).await?);
    if !tags.is_empty() {
        db::outbounds::retain_tags(&state.db, &tags).await?;
    }
    service::apply(&state)
        .await
        .map_err(|err| crate::error::AppError::Apply(format!("已保存，但应用配置失败：{err}")))?;
    Ok(ok_msg("Xray 配置已保存并生效", Value::Null))
}

pub async fn xray_reset_outbound_traffic(
    State(state): State<AppState>,
    req: Request,
) -> AppResult<Json<Value>> {
    let params = read_params(req).await?;
    if let Some(tag) = params
        .get("tag")
        .map(|value| value.trim())
        .filter(|value| !value.is_empty() && *value != "-alltags-")
    {
        db::outbounds::reset_traffic(&state.db, tag).await?;
        Ok(ok_msg(format!("已重置出站「{tag}」流量"), Value::Null))
    } else {
        db::outbounds::reset_all(&state.db).await?;
        Ok(ok_msg("已重置全部出站流量", Value::Null))
    }
}

pub async fn xray_set_outbound_limit(
    State(state): State<AppState>,
    req: Request,
) -> AppResult<Json<Value>> {
    let params = read_params(req).await?;
    let tag = params.get("tag").map(|v| v.trim()).unwrap_or("");
    if tag.is_empty() {
        return Ok(fail("缺少出站标签"));
    }
    if let Some(old_tag) = params
        .get("oldTag")
        .map(|v| v.trim())
        .filter(|v| !v.is_empty() && *v != tag)
    {
        db::outbounds::rename_tag(&state.db, old_tag, tag).await?;
    }

    let total_param = match params
        .get("total")
        .map(|v| v.trim())
        .filter(|v| !v.is_empty())
    {
        Some(raw) => match raw.parse::<i64>() {
            Ok(val) if val >= 0 => Some(val),
            _ => return Ok(fail("总流量必须为非负整数")),
        },
        None => None,
    };
    let enabled_param = match params
        .get("enabled")
        .map(|v| v.trim())
        .filter(|v| !v.is_empty())
    {
        Some(raw) => match raw.to_ascii_lowercase().as_str() {
            "true" | "1" => Some(true),
            "false" | "0" => Some(false),
            _ => return Ok(fail("enabled 参数无效")),
        },
        None => None,
    };

    let current_month = crate::traffic::month_key(db::models::now());
    if let Some(total) = total_param {
        db::outbounds::set_total(&state.db, tag, total, &current_month).await?;
    }

    let mut need_apply = false;
    let mut auto_disabled: Option<crate::notify::OutboundQuotaDisable> = None;

    if let Some(enabled) = enabled_param {
        if enabled {
            if let Some(row) = db::outbounds::get(&state.db, tag).await? {
                if row.total > 0 && (row.up >= row.total || row.down >= row.total) {
                    return Ok(fail(
                        "该出站已达到本月流量上限，请先重置流量或调大月度总流量后再启用",
                    ));
                }
            }
        }
        db::outbounds::set_enable(&state.db, tag, enabled, false).await?;
        need_apply = true;
    } else if total_param.is_some() {
        if let Some(row) = db::outbounds::get(&state.db, tag).await? {
            if row.enabled && row.total > 0 && (row.up >= row.total || row.down >= row.total) {
                db::outbounds::set_enable(&state.db, tag, false, true).await?;
                need_apply = true;
                auto_disabled = Some(crate::notify::OutboundQuotaDisable {
                    tag: row.tag,
                    up: row.up,
                    down: row.down,
                    total: row.total,
                });
            }
        }
    }

    if need_apply {
        service::apply(&state).await.map_err(|err| {
            crate::error::AppError::Apply(format!("已保存，但应用配置失败：{err}"))
        })?;
    }
    if let Some(item) = auto_disabled {
        crate::notify::spawn_outbound_quota_disabled(state.clone(), vec![item]);
    }
    state.refresh_notify.notify_one();

    let row = db::outbounds::get(&state.db, tag).await?;
    let payload = match row {
        Some(row) => json!({
            "tag": row.tag,
            "up": row.up,
            "down": row.down,
            "total": row.total,
            "enabled": row.enabled,
        }),
        None => json!({
            "tag": tag,
            "up": 0,
            "down": 0,
            "total": total_param.unwrap_or(0),
            "enabled": enabled_param.unwrap_or(true),
        }),
    };
    Ok(ok_msg(format!("已更新出站「{tag}」限额设置"), payload))
}
