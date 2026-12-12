use std::{
    collections::HashSet,
    path::{Path, PathBuf},
};

use serde_json::{json, Value};

use crate::{panel_log, service, state::AppState, xray::XrayLogEntry};

// Access logs can be large; read at most about a megabyte from the tail so a
// huge file never becomes a large allocation.
const MAX_TAIL_BYTES: u64 = 1024 * 1024;

pub fn panel_lines(state: &AppState, limit: usize) -> Vec<String> {
    panel_log::recent(&state.panel_logs, limit)
}

/// Resolve `log.error` / `log.access` from the generated Xray extra config and
/// return the lines currently in that file.
///
/// Xray resolves relative paths against its working directory, and the panel
/// starts it without changing the cwd, so `current_dir()` is the same base.
/// For `error` logs, Xray emits pre-init warnings (such as deprecation notices
/// during config build) and fatal stderr output directly to stdout/stderr
/// before `app/log` opens `log.error`, so we merge the supervisor's captured
/// process output into the error log view even when `log.error` is configured.
pub async fn xray_payload(state: &AppState, file: &str, limit: usize) -> Value {
    let kind = if file.eq_ignore_ascii_case("access") {
        "access"
    } else {
        "error"
    };
    let extra = service::load_extra(state).await.unwrap_or(Value::Null);
    let raw = extra
        .get("log")
        .and_then(|log| log.get(kind))
        .and_then(Value::as_str);
    let path = resolve_log_path(raw);
    let configured = path.is_some();
    let mut exists = false;
    let mut fallback = false;

    let lines = match path.as_ref() {
        Some(path) => match tail_lines(path, limit).await {
            Some(file_lines) => {
                exists = true;
                if kind == "error" && !same_log_path(path, &state.cfg.active_xray_log_path()) {
                    let proc_entries = process_entries(state).await;
                    merge_error_and_process_lines(file_lines, proc_entries, limit)
                } else {
                    file_lines
                }
            }
            None if kind == "error" => process_lines(state, limit).await,
            None => Vec::new(),
        },
        None if kind == "error" => {
            fallback = true;
            process_lines(state, limit).await
        }
        None => Vec::new(),
    };

    json!({
        "kind": kind,
        "configured": configured,
        "path": path.as_ref().map(|path| path.display().to_string()),
        "exists": exists,
        "fallback": fallback,
        "lines": lines,
    })
}

async fn process_entries(state: &AppState) -> Vec<XrayLogEntry> {
    let buffer = state.xray_logs.lock().await;
    buffer
        .iter()
        .filter(|entry| entry.line.starts_with("[stdout]") || entry.line.starts_with("[stderr]"))
        .cloned()
        .collect()
}

async fn process_lines(state: &AppState, limit: usize) -> Vec<String> {
    let mut lines: Vec<String> = process_entries(state)
        .await
        .into_iter()
        .map(|entry| entry.line)
        .collect();
    let skip = lines.len().saturating_sub(limit);
    lines.split_off(skip)
}

fn same_log_path(left: &Path, right: &Path) -> bool {
    if left == right {
        return true;
    }
    match (std::fs::canonicalize(left), std::fs::canonicalize(right)) {
        (Ok(a), Ok(b)) => a == b,
        _ => false,
    }
}

fn strip_stream_prefix(line: &str) -> Option<&str> {
    let rest = line
        .strip_prefix("[stdout]")
        .or_else(|| line.strip_prefix("[stderr]"))?;
    Some(rest.strip_prefix(' ').unwrap_or(rest))
}

/// Extract an Xray log timestamp prefix (`YYYY/MM/DD HH:MM:SS` with optional
/// fractional seconds `.ffffff`).
fn extract_xray_timestamp(line: &str) -> Option<&str> {
    let bytes = line.as_bytes();
    if bytes.len() < 19 {
        return None;
    }
    let is_digits = |range: std::ops::Range<usize>| bytes[range].iter().all(|b| b.is_ascii_digit());
    if !(is_digits(0..4)
        && bytes[4] == b'/'
        && is_digits(5..7)
        && bytes[7] == b'/'
        && is_digits(8..10)
        && bytes[10] == b' '
        && is_digits(11..13)
        && bytes[13] == b':'
        && is_digits(14..16)
        && bytes[16] == b':'
        && is_digits(17..19))
    {
        return None;
    }
    let mut end = 19;
    if bytes.get(end) == Some(&b'.') {
        let frac_start = end + 1;
        let mut frac_end = frac_start;
        while frac_end < bytes.len() && bytes[frac_end].is_ascii_digit() {
            frac_end += 1;
        }
        if frac_end > frac_start {
            end = frac_end;
        }
    }
    if end < bytes.len() && !bytes[end].is_ascii_whitespace() {
        return None;
    }
    Some(&line[..end])
}

fn merge_error_and_process_lines(
    file_lines: Vec<String>,
    proc_entries: Vec<XrayLogEntry>,
    limit: usize,
) -> Vec<String> {
    if proc_entries.is_empty() {
        let skip = file_lines.len().saturating_sub(limit);
        return file_lines.into_iter().skip(skip).collect();
    }

    let file_set: HashSet<String> = file_lines.iter().cloned().collect();
    let first_file_ts = file_lines
        .iter()
        .find_map(|line| extract_xray_timestamp(line).map(str::to_string));

    struct MergedLine {
        sort_ts: Option<String>,
        // 0 = process stdout/stderr (pre-init warnings), 1 = log.error file
        origin: u8,
        seq: usize,
        text: String,
    }

    let mut merged = Vec::with_capacity(file_lines.len() + proc_entries.len());
    let mut last_file_ts: Option<String> = None;
    for (seq, line) in file_lines.into_iter().enumerate() {
        if let Some(ts) = extract_xray_timestamp(&line) {
            last_file_ts = Some(ts.to_string());
        }
        let sort_ts = last_file_ts.clone().or_else(|| first_file_ts.clone());
        merged.push(MergedLine {
            sort_ts,
            origin: 1,
            seq,
            text: line,
        });
    }

    for (seq, entry) in proc_entries.into_iter().enumerate() {
        let Some(body) = strip_stream_prefix(&entry.line) else {
            continue;
        };
        if body.trim().is_empty() || file_set.contains(body) {
            continue;
        }
        let sort_ts = extract_xray_timestamp(body)
            .map(str::to_string)
            .or_else(|| (!entry.captured_at.is_empty()).then_some(entry.captured_at));
        merged.push(MergedLine {
            sort_ts,
            origin: 0,
            seq,
            text: entry.line,
        });
    }

    merged.sort_by(|left, right| {
        left.sort_ts
            .cmp(&right.sort_ts)
            .then_with(|| left.origin.cmp(&right.origin))
            .then_with(|| left.seq.cmp(&right.seq))
    });

    let skip = merged.len().saturating_sub(limit);
    merged
        .into_iter()
        .skip(skip)
        .map(|item| item.text)
        .collect()
}

pub(crate) fn resolve_log_path(raw: Option<&str>) -> Option<PathBuf> {
    let raw = raw?.trim();
    if raw.is_empty() || raw.eq_ignore_ascii_case("none") {
        return None;
    }
    let path = PathBuf::from(raw);
    if path.is_absolute() {
        Some(path)
    } else {
        std::env::current_dir().ok().map(|cwd| cwd.join(path))
    }
}

/// Last `limit` lines of a file, reading backwards in 16 KiB chunks. Returns
/// `None` when the file cannot be opened (missing/unreadable), so callers can
/// distinguish "empty log" from "no log file".
pub(crate) async fn tail_lines(path: &Path, limit: usize) -> Option<Vec<String>> {
    use tokio::io::{AsyncReadExt, AsyncSeekExt};

    let mut file = tokio::fs::File::open(path).await.ok()?;
    let length = file.metadata().await.ok()?.len();
    if length == 0 {
        return Some(Vec::new());
    }

    const CHUNK: u64 = 16 * 1024;
    let mut position = length;
    let mut buffer: Vec<u8> = Vec::new();
    let mut newlines = 0usize;
    let mut consumed = 0u64;
    while position > 0 && newlines <= limit && consumed < MAX_TAIL_BYTES {
        let start = position.saturating_sub(CHUNK);
        let mut chunk = vec![0u8; (position - start) as usize];
        file.seek(std::io::SeekFrom::Start(start)).await.ok()?;
        file.read_exact(&mut chunk).await.ok()?;
        consumed += chunk.len() as u64;
        newlines += chunk.iter().filter(|byte| **byte == b'\n').count();
        chunk.extend_from_slice(&buffer);
        buffer = chunk;
        position = start;
    }

    let text = String::from_utf8_lossy(&buffer);
    let mut lines: Vec<String> = text.lines().map(str::to_string).collect();
    let keep_from = lines.len().saturating_sub(limit);
    Some(lines.split_off(keep_from))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Write;

    #[test]
    fn log_path_handles_none_relative_and_absolute_values() {
        assert_eq!(resolve_log_path(None), None);
        assert_eq!(resolve_log_path(Some("")), None);
        assert_eq!(resolve_log_path(Some(" none ")), None);
        // Use a platform-absolute path so this also runs on the Windows dev
        // machine; production paths are Unix-style.
        let absolute = if cfg!(windows) {
            r"C:\xray\access.log"
        } else {
            "/var/log/xray/access.log"
        };
        assert_eq!(
            resolve_log_path(Some(absolute)),
            Some(PathBuf::from(absolute))
        );
        let relative = resolve_log_path(Some("./access.log")).expect("relative path");
        assert!(relative.is_absolute());
        assert!(relative.ends_with("access.log"));
    }

    #[tokio::test]
    async fn tail_returns_only_the_last_lines() {
        let path = std::env::temp_dir().join(format!(
            "xray-panel-tail-{}-{}.log",
            std::process::id(),
            "last"
        ));
        {
            let mut file = std::fs::File::create(&path).unwrap();
            for i in 0..10 {
                writeln!(file, "line {i}").unwrap();
            }
        }
        let lines = tail_lines(&path, 3).await.unwrap();
        assert_eq!(lines, vec!["line 7", "line 8", "line 9"]);
        let _ = std::fs::remove_file(&path);
    }

    #[tokio::test]
    async fn tail_missing_file_returns_none() {
        let path = std::env::temp_dir().join(format!(
            "xray-panel-tail-{}-{}.log",
            std::process::id(),
            "missing"
        ));
        let _ = std::fs::remove_file(&path);
        assert!(tail_lines(&path, 10).await.is_none());
    }

    #[test]
    fn extract_xray_timestamp_parses_standard_and_fractional_formats() {
        assert_eq!(
            extract_xray_timestamp("2026/12/12 22:24:33.275023 [Warning] core: Xray started"),
            Some("2026/12/12 22:24:33.275023")
        );
        assert_eq!(
            extract_xray_timestamp("2026/12/12 22:24:33 [Warning] core: Xray started"),
            Some("2026/12/12 22:24:33")
        );
        assert_eq!(
            extract_xray_timestamp("Xray 26.11.9 (Xray, Penetrates Everything.)"),
            None
        );
    }

    #[test]
    fn merge_error_log_includes_pre_init_deprecation_warnings_in_order() {
        let file_lines =
            vec!["2026/12/12 22:24:33.275023 [Warning] core: Xray 26.11.9 started".to_string()];
        let proc_entries = vec![
            XrayLogEntry {
                line: "[stdout] Xray 26.11.9 (Xray, Penetrates Everything.)".to_string(),
                captured_at: "2026/12/12 22:24:33.100000".to_string(),
            },
            XrayLogEntry {
                line: "[stderr] XRAY: common/errors: The feature Shadowsocks (with no Forward Secrecy, etc.) is deprecated, not recommended for using and might be removed. Please migrate to VLESS Encryption as soon as possible.".to_string(),
                captured_at: "2026/12/12 22:24:33.180000".to_string(),
            },
            // Duplicate of a line already in log.error must not appear twice.
            XrayLogEntry {
                line: "[stdout] 2026/12/12 22:24:33.275023 [Warning] core: Xray 26.11.9 started"
                    .to_string(),
                captured_at: "2026/12/12 22:24:33.275023".to_string(),
            },
        ];

        let merged = merge_error_and_process_lines(file_lines, proc_entries, 100);
        assert_eq!(merged.len(), 3);
        assert!(merged[0].contains("Xray 26.11.9 (Xray"));
        assert!(merged[1].contains("The feature Shadowsocks"));
        assert_eq!(
            merged[2],
            "2026/12/12 22:24:33.275023 [Warning] core: Xray 26.11.9 started"
        );
    }

    #[test]
    fn merge_error_log_respects_limit_keeping_newest_lines() {
        let file_lines = vec![
            "2026/12/12 22:20:00.000000 [Warning] old line".to_string(),
            "2026/12/12 22:24:33.275023 [Warning] core: Xray 26.11.9 started".to_string(),
        ];
        let proc_entries = vec![XrayLogEntry {
            line: "[stdout] 2026/12/12 22:24:33.150000 [Warning] common/errors: deprecated"
                .to_string(),
            captured_at: "2026/12/12 22:24:33.150000".to_string(),
        }];

        let merged = merge_error_and_process_lines(file_lines, proc_entries, 2);
        assert_eq!(merged.len(), 2);
        assert!(merged[0].contains("common/errors: deprecated"));
        assert!(merged[1].contains("core: Xray 26.11.9 started"));
    }
}
