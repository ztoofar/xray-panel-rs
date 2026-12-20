use std::{net::IpAddr, time::Duration};

use axum::http::HeaderMap;
use serde_json::json;

use crate::{db, state::AppState};

const TIMEOUT_SECS: u64 = 10;
const MAX_FIELD_CHARS: usize = 100;

// The panel is normally behind a reverse proxy, so the socket peer is the proxy.
// Trust the conventional client-IP headers; an operator exposing the panel
// directly must not rely on them for security decisions.
pub(crate) fn real_ip(headers: &HeaderMap, peer: IpAddr) -> IpAddr {
    let header_ip = |name: &str| {
        headers
            .get(name)
            .and_then(|value| value.to_str().ok())
            .and_then(|value| value.trim().parse().ok())
    };
    header_ip("x-real-ip")
        .or_else(|| header_ip("cf-connecting-ip"))
        .or_else(|| {
            headers
                .get("x-forwarded-for")
                .and_then(|value| value.to_str().ok())
                .and_then(|value| value.split(',').next())
                .and_then(|value| value.trim().parse().ok())
        })
        .unwrap_or(peer)
}

fn clean_field(value: &str) -> String {
    let cleaned: String = value
        .chars()
        .map(|ch| if ch.is_control() { ' ' } else { ch })
        .take(MAX_FIELD_CHARS)
        .collect();
    let cleaned = cleaned.trim();
    if cleaned.is_empty() {
        "(空)".into()
    } else {
        cleaned.to_string()
    }
}

pub(crate) fn spawn_failed_login(
    state: AppState,
    ip: IpAddr,
    username: &str,
    source: &'static str,
) {
    let username = clean_field(username);
    tokio::spawn(async move {
        if let Err(err) = send_failed_login(&state, ip, &username, source).await {
            tracing::warn!(error = %err, "login failure webhook failed");
        }
    });
}

async fn send_failed_login(
    state: &AppState,
    ip: IpAddr,
    username: &str,
    source: &'static str,
) -> anyhow::Result<()> {
    let content = format!(
        "【Lumen 面板登录失败】\n账户：{username}\n真实 IP：{ip}\n时间：{}\n来源：{source}",
        china_now().format("%Y-%m-%d %H:%M:%S +08:00"),
    );
    send_text(state, content).await
}

pub(crate) struct OutboundQuotaDisable {
    pub tag: String,
    pub up: i64,
    pub down: i64,
    pub total: i64,
}

pub(crate) fn spawn_outbound_quota_disabled(state: AppState, items: Vec<OutboundQuotaDisable>) {
    if items.is_empty() {
        return;
    }
    tokio::spawn(async move {
        let content = format_outbound_quota_disabled(&items, china_now());
        if let Err(err) = send_text(&state, content).await {
            tracing::warn!(error = %err, "outbound traffic limit notification failed");
        }
    });
}

fn format_outbound_quota_disabled(
    items: &[OutboundQuotaDisable],
    at: chrono::DateTime<chrono::FixedOffset>,
) -> String {
    let mut content = String::from(
        "【Lumen 出站月度流量超限停用】\n以下出站节点因本月流量达到上限已自动停用（下月初将自动重置并恢复）：",
    );
    for item in items {
        let reason = match (item.up >= item.total, item.down >= item.total) {
            (true, true) => "上行与下行",
            (true, false) => "上行",
            (false, true) => "下行",
            (false, false) => "流量",
        };
        content.push_str(&format!(
            "\n- {}（触发：{}，上行：{}，下行：{}，月限额：{}）",
            clean_field(&item.tag),
            reason,
            format_bytes(item.up),
            format_bytes(item.down),
            format_bytes(item.total),
        ));
    }
    content.push_str(&format!(
        "\n时间：{}",
        at.format("%Y-%m-%d %H:%M:%S +08:00")
    ));
    content
}

pub(crate) fn spawn_outbound_monthly_restored(state: AppState, tags: Vec<String>, month: String) {
    if tags.is_empty() {
        return;
    }
    tokio::spawn(async move {
        let content = format_outbound_monthly_restored(&tags, &month, china_now());
        if let Err(err) = send_text(&state, content).await {
            tracing::warn!(error = %err, "outbound monthly reset notification failed");
        }
    });
}

fn format_outbound_monthly_restored(
    tags: &[String],
    month: &str,
    at: chrono::DateTime<chrono::FixedOffset>,
) -> String {
    let mut content = format!(
        "【Lumen 出站月初流量重置】\n已进入 {month}，以下出站节点月度流量已重置并自动恢复启用："
    );
    for tag in tags {
        content.push_str(&format!("\n- {}", clean_field(tag)));
    }
    content.push_str(&format!(
        "\n时间：{}",
        at.format("%Y-%m-%d %H:%M:%S +08:00")
    ));
    content
}

pub(crate) fn spawn_audit_log_limit(
    state: AppState,
    path: String,
    size_bytes: u64,
    limit_bytes: u64,
    truncated: bool,
) {
    tokio::spawn(async move {
        let content =
            format_audit_log_limit(&path, size_bytes, limit_bytes, truncated, china_now());
        if let Err(err) = send_text(&state, content).await {
            tracing::warn!(error = %err, "audit log size limit notification failed");
        }
    });
}

fn format_audit_log_limit(
    path: &str,
    size_bytes: u64,
    limit_bytes: u64,
    truncated: bool,
    at: chrono::DateTime<chrono::FixedOffset>,
) -> String {
    let action = if truncated {
        "已自动完成解析并截断清理以释放磁盘空间"
    } else {
        "当前为自定义日志路径（面板未自动截断），请及时手动清理或配置轮转"
    };
    format!(
        "【Lumen 审计日志文件达到上限】\n日志路径：{}\n当前大小：{}\n设定上限：{}\n处理结果：{}\n时间：{}",
        clean_field(path),
        format_bytes(size_bytes as i64),
        format_bytes(limit_bytes as i64),
        action,
        at.format("%Y-%m-%d %H:%M:%S +08:00"),
    )
}

fn format_bytes(bytes: i64) -> String {
    const UNITS: [&str; 5] = ["B", "KB", "MB", "GB", "TB"];
    let mut value = bytes.max(0) as f64;
    let mut idx = 0;
    while value >= 1024.0 && idx + 1 < UNITS.len() {
        value /= 1024.0;
        idx += 1;
    }
    if idx == 0 {
        format!("{} B", bytes.max(0))
    } else {
        format!("{value:.2} {}", UNITS[idx])
    }
}

fn china_now() -> chrono::DateTime<chrono::FixedOffset> {
    let offset = chrono::FixedOffset::east_opt(8 * 3600).expect("UTC+8 is valid");
    chrono::Utc::now().with_timezone(&offset)
}

/// Send one WeCom group-robot text message. A missing webhook is a no-op so
/// every caller can reuse this without checking the setting first.
pub(crate) async fn send_text(state: &AppState, content: String) -> anyhow::Result<()> {
    let Some(url) = webhook_url(state).await else {
        return Ok(());
    };
    let payload = json!({
        "msgtype": "text",
        "text": { "content": content },
    });
    let body = serde_json::to_string(&payload)?;
    let success = tokio::task::spawn_blocking(move || -> Result<bool, ureq::Error> {
        let agent: ureq::Agent = ureq::Agent::config_builder()
            .timeout_global(Some(Duration::from_secs(TIMEOUT_SECS)))
            .build()
            .into();
        let response = agent
            .post(&url)
            .header("Content-Type", "application/json")
            .send(body)?;
        Ok(response.status().is_success())
    })
    .await
    .map_err(|err| anyhow::anyhow!("Webhook 发送任务失败：{err}"))??;
    if !success {
        tracing::warn!("webhook returned non-2xx");
    }
    Ok(())
}

async fn webhook_url(state: &AppState) -> Option<String> {
    let values = db::settings::get_all(&state.db).await.ok()?;
    let stored: serde_json::Value = serde_json::from_str(values.get("x3ui_settings")?).ok()?;
    stored
        .get("loginNotifyWebhook")
        .and_then(|value| value.as_str())
        .map(str::trim)
        .filter(|value| !value.is_empty())
        .map(str::to_string)
}

#[cfg(test)]
mod tests {
    use chrono::TimeZone;

    use super::*;

    fn headers(pairs: &[(&'static str, &str)]) -> HeaderMap {
        let mut map = HeaderMap::new();
        for (name, value) in pairs {
            map.insert(*name, value.parse().unwrap());
        }
        map
    }

    #[test]
    fn real_ip_prefers_proxy_headers_in_order() {
        let peer: IpAddr = "127.0.0.1".parse().unwrap();
        assert_eq!(
            real_ip(
                &headers(&[
                    ("x-real-ip", "203.0.113.9"),
                    ("cf-connecting-ip", "198.51.100.4"),
                    ("x-forwarded-for", "192.0.2.7, 10.0.0.1"),
                ]),
                peer
            ),
            "203.0.113.9".parse::<IpAddr>().unwrap()
        );
        assert_eq!(
            real_ip(
                &headers(&[("x-forwarded-for", "192.0.2.7, 10.0.0.1")]),
                peer
            ),
            "192.0.2.7".parse::<IpAddr>().unwrap()
        );
        assert_eq!(real_ip(&headers(&[]), peer), peer);
    }

    #[test]
    fn clean_field_strips_control_characters_and_limits_length() {
        assert_eq!(clean_field("  admin\nsecond line  "), "admin second line");
        assert_eq!(clean_field(""), "(空)");
        assert_eq!(clean_field(&"a".repeat(200)).chars().count(), 100);
    }

    #[test]
    fn outbound_quota_message_reports_trigger_direction_and_formatted_sizes() {
        let at = chrono::FixedOffset::east_opt(8 * 3600)
            .unwrap()
            .with_ymd_and_hms(2026, 12, 9, 19, 30, 0)
            .unwrap();
        let text = format_outbound_quota_disabled(
            &[
                OutboundQuotaDisable {
                    tag: "hk-up".into(),
                    up: 1024 * 1024 * 1024,
                    down: 512 * 1024 * 1024,
                    total: 1024 * 1024 * 1024,
                },
                OutboundQuotaDisable {
                    tag: "hk-down".into(),
                    up: 100,
                    down: 2 * 1024 * 1024 * 1024,
                    total: 1024 * 1024 * 1024,
                },
            ],
            at,
        );
        assert!(
            text.contains("hk-up（触发：上行，上行：1.00 GB，下行：512.00 MB，月限额：1.00 GB）")
        );
        assert!(text.contains("hk-down（触发：下行，上行：100 B，下行：2.00 GB，月限额：1.00 GB）"));
        assert!(text.contains("2026-12-09 19:30:00 +08:00"));

        let restored = format_outbound_monthly_restored(&["hk-up".into()], "2027-01", at);
        assert!(restored.contains("2027-01"));
        assert!(restored.contains("- hk-up"));
    }
}
