// The panel's reachable data set is small, but the 2-second billing/traffic
// loop allocates heavily and musl mallocng never returns freed groups to the
// OS (KNOWN-ISSUES H9). mimalloc purges freed pages instead of keeping the
// high-water mark, so the idle footprint stays bounded. See DECISIONS D069.
#[global_allocator]
static GLOBAL_ALLOC: mimalloc::MiMalloc = mimalloc::MiMalloc;

mod api;
mod audit;
mod auth;
mod config;
mod db;
mod error;
mod geodata;
mod jobs;
mod memlog;
mod memtrace;
mod notify;
mod outbound_check;
mod outbound_subs;
mod panel_log;
mod panel_update;
mod service;
mod state;
mod sys;
mod totp;
mod traffic;
mod updates;
mod web;
mod xray;

use std::{
    collections::{HashMap, VecDeque},
    net::{IpAddr, Ipv4Addr, SocketAddr},
    sync::{Arc, RwLock},
    time::Duration,
};

use anyhow::Context;
use tokio::sync::{Mutex, Notify};
use tracing_subscriber::{layer::SubscriberExt, util::SubscriberInitExt, EnvFilter, Layer};

use crate::{
    config::Config, db::models::now, panel_log::PanelLogBuffer, state::AppState,
    xray::config::DEFAULT_EXTRA_JSON,
};

fn main() -> anyhow::Result<()> {
    if std::env::args().skip(1).any(|arg| is_version_arg(&arg)) {
        // install.sh greps the binary for the LUMEN_VERSION marker before
        // running --version, so older builds are never executed to probe them.
        println!(
            "xray-panel-rs {} (LUMEN_VERSION={})",
            env!("CARGO_PKG_VERSION"),
            env!("CARGO_PKG_VERSION")
        );
        return Ok(());
    }
    if std::env::args().skip(1).any(|arg| arg == "--disable-2fa") {
        let db_path = resolve_cli_db_path();
        let runtime = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .context("创建 Tokio 运行时失败")?;
        runtime.block_on(async {
            let db = db::init(&db_path).await?;
            totp::disable(&db).await?;
            println!("已关闭面板两步验证（2FA），数据库：{}", db_path.display());
            Ok::<(), anyhow::Error>(())
        })?;
        return Ok(());
    }
    let cfg = Config::from_env()?;
    let panel_logs = init_tracing(&cfg);
    let runtime = tokio::runtime::Builder::new_multi_thread()
        .worker_threads(cfg.workers)
        .enable_all()
        .build()
        .context("创建 Tokio 运行时失败")?;
    runtime.block_on(run(cfg, panel_logs))
}

fn is_version_arg(arg: &str) -> bool {
    matches!(arg, "--version" | "-V")
}

/// Resolve the SQLite database path for CLI maintenance commands like
/// `--disable-2fa`: check `PANEL_DB`, then `/etc/xray-panel.env`, then the
/// standard systemd default `/etc/xray-panel/panel.db` when it exists.
fn resolve_cli_db_path() -> std::path::PathBuf {
    if let Ok(raw) = std::env::var("PANEL_DB") {
        let trimmed = raw.trim();
        if !trimmed.is_empty() {
            return std::path::PathBuf::from(trimmed);
        }
    }
    if let Ok(env_text) = std::fs::read_to_string("/etc/xray-panel.env") {
        for line in env_text.lines() {
            let trimmed = line.trim();
            if let Some(rest) = trimmed.strip_prefix("PANEL_DB=") {
                let value = rest.trim().trim_matches('"').trim_matches('\'');
                if !value.is_empty() {
                    return std::path::PathBuf::from(value);
                }
            }
        }
    }
    let default_linux = std::path::PathBuf::from("/etc/xray-panel/panel.db");
    if default_linux.exists() {
        return default_linux;
    }
    std::path::PathBuf::from("xray-panel.db")
}

fn init_tracing(cfg: &Config) -> PanelLogBuffer {
    let filter = EnvFilter::try_from_default_env().unwrap_or_else(|_| {
        let level = std::env::var("PANEL_LOG").unwrap_or_else(|_| "info".into());
        EnvFilter::new(format!("xray_panel_rs={level},tower_http=warn"))
    });
    // Three fmt layers: stdout keeps the normal output, the buffer serves the
    // live viewer, and the daily files keep history. All three render China
    // time so operators read one clock.
    let panel_logs = panel_log::buffer();
    let stdout_layer = tracing_subscriber::fmt::layer()
        .with_target(false)
        .with_timer(panel_log::ChinaTime)
        .compact()
        .with_filter(filter.clone());
    let buffer_layer = tracing_subscriber::fmt::layer()
        .with_target(true)
        .with_file(true)
        .with_line_number(true)
        .with_ansi(false)
        .with_timer(panel_log::ChinaTime)
        .with_writer(panel_log::PanelLogMakeWriter::new(panel_logs.clone()))
        .with_filter(filter.clone());
    let file_log = std::sync::Arc::new(panel_log::PanelFileLog::new(cfg.panel_log_dir.clone()));
    let file_layer = tracing_subscriber::fmt::layer()
        .with_target(true)
        .with_file(true)
        .with_line_number(true)
        .with_ansi(false)
        .with_timer(panel_log::ChinaTime)
        .with_writer(panel_log::PanelFileMakeWriter::new(file_log))
        .with_filter(filter);
    tracing_subscriber::registry()
        .with(stdout_layer)
        .with(buffer_layer)
        .with(file_layer)
        .init();
    panel_logs
}

async fn run(cfg: Config, panel_logs: PanelLogBuffer) -> anyhow::Result<()> {
    tracing::info!(
        version = env!("CARGO_PKG_VERSION"),
        workers = cfg.workers,
        "starting xray-panel-rs"
    );

    let db = db::init(&cfg.db_path).await?;
    seed_defaults(&db).await?;
    seed_admin(&cfg, &db).await?;
    // The settings page owns the listen address; PANEL_LISTEN is only the
    // bootstrap default until the admin saves one.
    let cfg = apply_saved_runtime(cfg, &db).await;
    let base_path = load_base_path(&db).await;

    let xray_logs = Arc::new(Mutex::new(VecDeque::new()));
    let xray = xray::XrayHandle::spawn(Arc::new(cfg.clone()), xray_logs.clone());
    let stats = xray::StatsClient::new(cfg.xray_api_url());
    // Slow browsers may lag; the newest traffic frame is the only one that
    // matters, so two slots plus Lagged-skip are enough. Each slot holds a
    // serialised frame (which grows with the number of active clients), so
    // keeping the ring small matters on low-memory panels.
    let (ws_events, _) = tokio::sync::broadcast::channel(2);
    let mem_log = Arc::new(panel_log::PanelFileLog::with_prefix(
        cfg.panel_log_dir.clone(),
        memlog::LOG_PREFIX,
    ));
    let state = AppState {
        db: db.clone(),
        cfg: Arc::new(cfg.clone()),
        xray,
        stats,
        xray_logs,
        panel_logs,
        ws_events,
        online: Arc::new(std::sync::Mutex::new(state::OnlineState::default())),
        login_limiter: Arc::new(Mutex::new(HashMap::new())),
        traffic_history: Arc::new(Mutex::new(VecDeque::with_capacity(240))),
        traffic_speeds: Arc::new(Mutex::new(state::TrafficSpeeds::default())),
        refresh_notify: Arc::new(Notify::new()),
        outbound_check: Arc::new(Mutex::new(None)),
        outbound_check_notify: Arc::new(Notify::new()),
        audit_notify: Arc::new(Notify::new()),
        mem_log: mem_log.clone(),
        base_path: Arc::new(RwLock::new(base_path)),
        applied: Arc::new(Mutex::new(service::AppliedConfig::default())),
        started_at: now(),
    };

    spawn_maintenance(state.clone());
    service::apply_on_start(&state).await;
    jobs::spawn(state.clone());
    outbound_subs::spawn(state.clone());
    outbound_check::spawn(state.clone());
    audit::spawn(state.clone());
    // Writes `panel-logs/memory-YYYY-MM-DD.log`; PANEL_MEMLOG_SECS=0 disables.
    memlog::spawn(state.clone(), mem_log);

    let listener = tokio::net::TcpListener::bind(cfg.listen)
        .await
        .with_context(|| format!("监听 {} 失败", cfg.listen))?;
    tracing::info!(listen = %cfg.listen, "panel listening");
    panel_update::cleanup_old_backups();

    axum::serve(
        listener,
        api::router(state.clone()).into_make_service_with_connect_info::<SocketAddr>(),
    )
    .with_graceful_shutdown(shutdown_signal())
    .await
    .context("HTTP 服务异常")?;

    state.xray.stop().await;
    tracing::info!("panel stopped");
    Ok(())
}

async fn apply_saved_runtime(mut cfg: Config, db: &db::Db) -> Config {
    let Ok(settings) = db::settings::ui_settings(db).await else {
        return cfg;
    };
    let listen = settings
        .get("webListen")
        .and_then(|value| value.as_str())
        .unwrap_or("")
        .trim();
    let port = settings.get("webPort").and_then(|value| {
        value
            .as_i64()
            .or_else(|| value.as_str().and_then(|text| text.parse().ok()))
    });
    let ip = if listen.is_empty() {
        Some(IpAddr::V4(Ipv4Addr::UNSPECIFIED))
    } else {
        listen.parse().ok()
    };
    if let (Some(ip), Some(port)) = (ip, port.and_then(|value| u16::try_from(value).ok())) {
        if port > 0 {
            cfg.listen = SocketAddr::new(ip, port);
        }
    }
    let path = |key: &str| {
        settings
            .get(key)
            .and_then(|value| value.as_str())
            .map(str::trim)
            .filter(|value| !value.is_empty())
            .map(std::path::PathBuf::from)
    };
    if let Some(bin) = path("xrayBin") {
        cfg.xray_bin = bin;
    }
    if let Some(config) = path("xrayConfig") {
        cfg.xray_config = config;
    }
    if let Some(log_file) = path("xrayLogFile") {
        cfg.xray_log_file = Some(log_file);
    }
    if let Some(api) = settings
        .get("xrayApiAddr")
        .and_then(|value| value.as_str())
        .map(str::trim)
        .filter(|value| !value.is_empty())
    {
        cfg.xray_api_addr = api.to_string();
    }
    if let Some(value) = settings
        .get("secureCookie")
        .and_then(|value| value.as_bool())
    {
        cfg.secure_cookie = value;
    }
    cfg
}

async fn seed_defaults(db: &db::Db) -> anyhow::Result<()> {
    db::settings::seed(
        db,
        &[
            ("panel_name", "Xray Panel"),
            ("public_address", ""),
            ("traffic_poll_secs", "5"),
            ("xray_extra", DEFAULT_EXTRA_JSON),
        ],
    )
    .await?;
    Ok(())
}

async fn seed_admin(cfg: &Config, db: &db::Db) -> anyhow::Result<()> {
    if db::users::count(db).await? > 0 {
        if let Ok(Some(user)) = db::users::find_by_username(db, &cfg.init_username).await {
            if auth::verify_password("admin", &user.password_hash) {
                tracing::warn!(
                    "default admin/admin credentials are still active; change the password now"
                );
            }
        }
        return Ok(());
    }

    let password = cfg
        .init_password
        .clone()
        .unwrap_or_else(|| "admin".to_string());
    let hash = auth::hash_password(&password)?;
    db::users::create(db, &cfg.init_username, &hash).await?;

    println!("============================================================");
    println!("  首次启动已创建管理员账号");
    println!("  用户名: {}", cfg.init_username);
    println!("  密码:   {password}");
    println!("  请登录后立即在“面板设置”中修改密码");
    println!("============================================================");
    tracing::warn!(
        username = %cfg.init_username,
        "initial admin created with default credentials unless PANEL_PASSWORD was set"
    );
    Ok(())
}

async fn load_base_path(db: &db::Db) -> String {
    db::settings::ui_settings(db)
        .await
        .ok()
        .and_then(|settings| {
            settings
                .get("webBasePath")
                .and_then(|value| value.as_str())
                .map(str::to_string)
        })
        .and_then(|raw| web::base_path::normalize(&raw))
        .unwrap_or_else(|| "/".to_string())
}

const MAINTENANCE_INTERVAL: Duration = Duration::from_secs(15 * 60);

fn spawn_maintenance(state: AppState) {
    tokio::spawn(async move {
        let mut ticker = tokio::time::interval(MAINTENANCE_INTERVAL);
        ticker.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Delay);
        // The first interval tick fires immediately; skip it so startup stays quiet.
        ticker.tick().await;
        loop {
            ticker.tick().await;
            let mem_before = memtrace::rss_kb();
            match db::sessions::purge_expired(&state.db, now()).await {
                Ok(0) => {}
                Ok(removed) => tracing::debug!(removed, "purged expired sessions"),
                Err(err) => tracing::warn!(error = %err, "purge sessions failed"),
            }
            release_memory(&state).await;
            memtrace::log_delta(
                &state.mem_log,
                "maintenance",
                mem_before,
                memtrace::rss_kb(),
            );
        }
    });
}

async fn release_memory(state: &AppState) {
    // SQLite page/temp caches are the largest reclaimable block the panel owns.
    if let Err(err) = sqlx::query("PRAGMA shrink_memory").execute(&state.db).await {
        tracing::debug!(error = %err, "sqlite shrink_memory failed");
    }
    state.lock_online().shrink_to_fit();
    state.xray_logs.lock().await.shrink_to_fit();
    if let Ok(mut logs) = state.panel_logs.lock() {
        logs.shrink_to_fit();
    }
    state.traffic_history.lock().await.shrink_to_fit();
    {
        let mut speeds = state.traffic_speeds.lock().await;
        speeds.inbounds.shrink_to_fit();
        speeds.clients.shrink_to_fit();
    }
    {
        let mut limiter = state.login_limiter.lock().await;
        let cutoff = now() - 60;
        limiter.retain(|_, attempts| {
            attempts.retain(|at| *at > cutoff);
            !attempts.is_empty()
        });
        limiter.shrink_to_fit();
    }
    trim_heap();
    tracing::debug!("maintenance: released idle panel memory");
}

#[cfg(all(target_os = "linux", target_env = "gnu"))]
fn trim_heap() {
    // glibc retains freed arenas; musl's mallocng madvises empty groups itself.
    unsafe {
        libc::malloc_trim(0);
    }
}

#[cfg(not(all(target_os = "linux", target_env = "gnu")))]
fn trim_heap() {}

async fn shutdown_signal() {
    let ctrl_c = async {
        let _ = tokio::signal::ctrl_c().await;
    };

    #[cfg(unix)]
    let terminate = async {
        match tokio::signal::unix::signal(tokio::signal::unix::SignalKind::terminate()) {
            Ok(mut signal) => {
                signal.recv().await;
            }
            Err(err) => tracing::warn!(error = %err, "SIGTERM handler unavailable"),
        }
    };

    #[cfg(not(unix))]
    let terminate = std::future::pending::<()>();

    tokio::select! {
        _ = ctrl_c => {},
        _ = terminate => {},
    }
    tracing::info!("shutdown signal received");
}

#[cfg(test)]
mod tests {
    use super::is_version_arg;

    #[test]
    fn version_flags_are_recognised() {
        assert!(is_version_arg("--version"));
        assert!(is_version_arg("-V"));
        assert!(!is_version_arg("--help"));
        assert!(!is_version_arg("version"));
        assert!(!is_version_arg(""));
    }
}
