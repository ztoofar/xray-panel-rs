use axum::{
    extract::{Request, State},
    Json,
};
use serde_json::{json, Map, Value};

use super::{fail, ok, read_params};
use crate::{db, error::AppResult, service, state::AppState};
pub async fn xray_outbounds_traffic(State(state): State<AppState>) -> AppResult<Json<Value>> {
    let rows = db::outbounds::list_traffic(&state.db).await?;
    Ok(ok(Value::Array(
        rows.into_iter()
            .map(|row| json!({ "tag": row.tag, "up": row.up, "down": row.down }))
            .collect(),
    )))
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
    let test_url = db::settings::get(&state.db, "outbound_test_url")
        .await
        .ok()
        .flatten()
        .filter(|value| !value.trim().is_empty())
        .unwrap_or_else(|| "https://www.google.com/generate_204".into());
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
        Ok(()) => ok(Value::Null),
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
    let extra = editable_extra_from_setting(&parsed);
    if let Some(url) = params.get("outboundTestUrl") {
        let url = if url.trim().is_empty() {
            "https://www.google.com/generate_204"
        } else {
            url.trim()
        };
        db::settings::set(&state.db, "outbound_test_url", url).await?;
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
    Ok(ok(Value::Null))
}

pub async fn xray_reset_outbound_traffic(
    State(state): State<AppState>,
    req: Request,
) -> AppResult<Json<Value>> {
    let params = read_params(req).await?;
    if let Some(tag) = params.get("tag").filter(|value| !value.trim().is_empty()) {
        db::outbounds::reset_traffic(&state.db, tag).await?;
    } else {
        db::outbounds::reset_all(&state.db).await?;
    }
    Ok(ok(Value::Null))
}
