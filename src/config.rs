use std::{env, net::SocketAddr, path::PathBuf};

use anyhow::{Context, Result};

#[derive(Clone, Debug)]
pub struct Config {
    pub listen: SocketAddr,
    pub db_path: PathBuf,
    pub panel_log_dir: PathBuf,
    pub xray_bin: PathBuf,
    pub xray_config: PathBuf,
    /// Optional explicit single-file override for Xray stdout/stderr capture.
    /// When `None`, the supervisor writes daily rotated `xray-YYYY-MM-DD.log`
    /// files inside `panel_log_dir`.
    pub xray_log_file: Option<PathBuf>,
    pub xray_api_addr: String,
    pub init_username: String,
    pub init_password: Option<String>,
    pub workers: usize,
    pub secure_cookie: bool,
    /// Server-side emergency switch (`PANEL_DISABLE_2FA=1`) to bypass 2FA if
    /// the administrator loses their authenticator device.
    pub disable_2fa: bool,
}

impl Config {
    pub fn from_env() -> Result<Self> {
        let listen_raw = env::var("PANEL_LISTEN").unwrap_or_else(|_| "0.0.0.0:2053".into());
        let listen = listen_raw
            .parse::<SocketAddr>()
            .with_context(|| format!("invalid PANEL_LISTEN: {listen_raw}"))?;

        let workers = env::var("PANEL_WORKERS")
            .ok()
            .and_then(|v| v.parse::<usize>().ok())
            .unwrap_or(2)
            .max(1);

        let db_path: PathBuf = env::var("PANEL_DB")
            .unwrap_or_else(|_| "xray-panel.db".into())
            .into();
        let panel_log_dir = resolve_panel_log_dir(&db_path);
        let xray_log_file = env::var("PANEL_XRAY_LOG")
            .ok()
            .map(|value| value.trim().to_string())
            .filter(|value| !value.is_empty())
            .map(PathBuf::from);
        Ok(Self {
            listen,
            db_path,
            panel_log_dir,
            xray_bin: env::var("XRAY_BIN")
                .unwrap_or_else(|_| "/usr/local/bin/xray".into())
                .into(),
            xray_config: env::var("XRAY_CONFIG")
                .unwrap_or_else(|_| "/usr/local/etc/xray/config.json".into())
                .into(),
            xray_log_file,
            xray_api_addr: env::var("XRAY_API_ADDR").unwrap_or_else(|_| "127.0.0.1:10085".into()),
            init_username: env::var("PANEL_USERNAME").unwrap_or_else(|_| "admin".into()),
            init_password: env::var("PANEL_PASSWORD").ok().filter(|v| !v.is_empty()),
            workers,
            secure_cookie: env::var("PANEL_SECURE_COOKIE")
                .map(|v| v == "1" || v.eq_ignore_ascii_case("true"))
                .unwrap_or(false),
            disable_2fa: env::var("PANEL_DISABLE_2FA")
                .map(|v| v == "1" || v.eq_ignore_ascii_case("true"))
                .unwrap_or(false),
        })
    }

    pub fn xray_api_url(&self) -> String {
        format!("http://{}", self.xray_api_addr)
    }

    pub fn xray_api_port(&self) -> u16 {
        self.xray_api_addr
            .rsplit(':')
            .next()
            .and_then(|p| p.parse().ok())
            .unwrap_or(10085)
    }

    /// Current path where Xray stdout/stderr is persisted (either the explicit
    /// single-file override or today's daily rotated file in `panel_log_dir`).
    pub fn active_xray_log_path(&self) -> PathBuf {
        match &self.xray_log_file {
            Some(path) => path.clone(),
            None => crate::panel_log::PanelFileLog::daily_path(
                &self.panel_log_dir,
                crate::xray::XRAY_LOG_PREFIX,
            ),
        }
    }
}

fn resolve_panel_log_dir(db_path: &std::path::Path) -> PathBuf {
    resolve_panel_log_dir_with(
        db_path,
        env::var("PANEL_LOG_DIR").ok().as_deref(),
        env::var("LOGS_DIRECTORY").ok().as_deref(),
    )
}

fn resolve_panel_log_dir_with(
    db_path: &std::path::Path,
    explicit: Option<&str>,
    systemd_logs_dir: Option<&str>,
) -> PathBuf {
    if let Some(dir) = explicit.map(str::trim).filter(|value| !value.is_empty()) {
        return PathBuf::from(dir);
    }
    // systemd populates LOGS_DIRECTORY when LogsDirectory= is configured;
    // colon-separated when multiple directories are declared.
    if let Some(dir) = systemd_logs_dir
        .and_then(|raw| raw.split(':').next())
        .map(str::trim)
        .filter(|value| !value.is_empty())
    {
        return PathBuf::from(dir);
    }
    db_path
        .parent()
        .filter(|parent| !parent.as_os_str().is_empty())
        .map(|parent| parent.join("panel-logs"))
        .unwrap_or_else(|| PathBuf::from("panel-logs"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn panel_log_dir_prefers_explicit_then_systemd_then_db_sibling() {
        let db = PathBuf::from("/etc/xray-panel/panel.db");
        assert_eq!(
            resolve_panel_log_dir_with(&db, Some("/custom/logs"), Some("/var/log/xray-panel")),
            PathBuf::from("/custom/logs")
        );
        assert_eq!(
            resolve_panel_log_dir_with(&db, Some("  "), Some("/var/log/xray-panel")),
            PathBuf::from("/var/log/xray-panel")
        );
        assert_eq!(
            resolve_panel_log_dir_with(&db, None, Some("/var/log/xray-panel:/var/log/other")),
            PathBuf::from("/var/log/xray-panel")
        );
        assert_eq!(
            resolve_panel_log_dir_with(&db, None, None),
            PathBuf::from("/etc/xray-panel/panel-logs")
        );
    }
}
