use chrono::{FixedOffset, TimeZone};
use qrcode::{render::svg, QrCode};

pub fn format_bytes(bytes: i64) -> String {
    let neg = bytes < 0;
    let mut val = (bytes as i128).unsigned_abs() as f64;
    let units = ["B", "KB", "MB", "GB", "TB", "PB"];
    let mut idx = 0;
    while val >= 1024.0 && idx + 1 < units.len() {
        val /= 1024.0;
        idx += 1;
    }
    let sign = if neg { "-" } else { "" };
    if idx == 0 {
        format!("{sign}{} B", val as u64)
    } else {
        format!("{sign}{val:.2} {}", units[idx])
    }
}

pub fn format_speed(bytes_per_sec: f64) -> String {
    format!("{}/s", format_bytes(bytes_per_sec.max(0.0) as i64))
}

pub fn format_uptime(secs: u64) -> String {
    let days = secs / 86400;
    let hours = (secs % 86400) / 3600;
    let mins = (secs % 3600) / 60;
    if days > 0 {
        format!("{days}天 {hours}时 {mins}分")
    } else if hours > 0 {
        format!("{hours}时 {mins}分")
    } else {
        format!("{mins}分 {}秒", secs % 60)
    }
}

/// 将毫秒或秒时间戳格式化为 UTC+8（北京时间）
pub fn format_timestamp_cn(ts: i64) -> String {
    if ts <= 0 {
        return "无限制".to_string();
    }
    let secs = if ts > 10_000_000_000 { ts / 1000 } else { ts };
    let tz = FixedOffset::east_opt(8 * 3600).unwrap();
    match tz.timestamp_opt(secs, 0).single() {
        Some(dt) => dt.format("%Y-%m-%d %H:%M").to_string(),
        None => "-".to_string(),
    }
}

pub fn percent(current: u64, total: u64) -> f64 {
    if total == 0 {
        return 0.0;
    }
    ((current as f64) / (total as f64) * 100.0).clamp(0.0, 100.0)
}

/// 生成二维码 SVG 字符串（纯 Rust，无需外部依赖）
pub fn generate_qr_svg(content: &str) -> Result<String, String> {
    let code = QrCode::new(content.as_bytes()).map_err(|e| e.to_string())?;
    let image = code
        .render::<svg::Color>()
        .min_dimensions(220, 220)
        .dark_color(svg::Color("#0f172a"))
        .light_color(svg::Color("#ffffff"))
        .quiet_zone(true)
        .build();
    Ok(image)
}

pub fn normalize_base_path(path: &str) -> String {
    let trimmed = path.trim();
    if trimmed.is_empty() || trimmed == "/" {
        return String::new();
    }
    let mut s = trimmed.trim_matches('/').to_string();
    if s.is_empty() {
        return String::new();
    }
    s.insert(0, '/');
    s
}

pub fn normalize_server_url(raw: &str) -> String {
    let trimmed = raw.trim().trim_end_matches('/');
    if trimmed.starts_with("http://") || trimmed.starts_with("https://") {
        trimmed.to_string()
    } else {
        format!("http://{trimmed}")
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_format_bytes() {
        assert_eq!(format_bytes(0), "0 B");
        assert_eq!(format_bytes(1024), "1.00 KB");
        assert_eq!(format_bytes(1024 * 1024 * 5), "5.00 MB");
    }

    #[test]
    fn test_normalize_paths() {
        assert_eq!(normalize_base_path("/"), "");
        assert_eq!(normalize_base_path("panel/"), "/panel");
        assert_eq!(normalize_base_path("/my/panel/"), "/my/panel");
        assert_eq!(
            normalize_server_url("192.168.1.1:2053/"),
            "http://192.168.1.1:2053"
        );
    }

    #[test]
    fn test_qr_svg() {
        let svg = generate_qr_svg("vless://test@127.0.0.1:443").unwrap();
        assert!(svg.contains("<svg"));
    }
}
