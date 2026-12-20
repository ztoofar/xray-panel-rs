use std::{
    collections::{HashMap, VecDeque},
    net::IpAddr,
    sync::{Arc, RwLock},
};

use serde::Serialize;
use tokio::sync::{broadcast, Mutex, Notify};

use crate::{
    config::Config,
    db::Db,
    outbound_check::OutboundCheckRun,
    panel_log::{PanelFileLog, PanelLogBuffer},
    service::AppliedConfig,
    xray::{LogBuffer, OnlineUser, StatsClient, XrayHandle},
};

#[derive(Clone)]
pub struct AppState {
    pub db: Db,
    pub cfg: Arc<Config>,
    pub xray: XrayHandle,
    pub stats: StatsClient,
    pub xray_logs: LogBuffer,
    pub panel_logs: PanelLogBuffer,
    // Serialized native speed snapshots (`{type,payload,time}`). Broadcast only
    // while a panel page holds the WS open; the payload already contains
    // bytes/second, so the browser never divides deltas itself.
    pub ws_events: broadcast::Sender<String>,
    // Online clients, per-client/inbound grace timestamps, and active inbound
    // tags share one synchronous mutex because they are always updated or
    // cleared together and never held across `.await`.
    pub online: Arc<std::sync::Mutex<OnlineState>>,
    pub login_limiter: Arc<Mutex<HashMap<IpAddr, Vec<i64>>>>,
    pub traffic_history: Arc<Mutex<VecDeque<TrafficPoint>>>,
    // Rates derived from this sample's deltas over the real elapsed interval.
    // Filled only while a speed page is watching; empty otherwise, so an idle
    // panel never pays for rate computation.
    pub traffic_speeds: Arc<Mutex<TrafficSpeeds>>,
    // Wakes the traffic job early when the admin changes the poll interval.
    pub refresh_notify: Arc<Notify>,
    // Latest periodic outbound connectivity check, for the advanced settings page.
    pub outbound_check: Arc<Mutex<Option<OutboundCheckRun>>>,
    // Wakes the outbound checker after its settings are saved.
    pub outbound_check_notify: Arc<Notify>,
    // Wakes the access-audit log collector when audit settings change.
    pub audit_notify: Arc<Notify>,
    // Shared `panel-logs/memory-YYYY-MM-DD.log` writer: the sampler appends
    // one snapshot per interval, memtrace appends qualifying request/job
    // deltas between them.
    pub mem_log: Arc<PanelFileLog>,
    // Normalized panel URL prefix (`/` or `/secret/`). Read per request, so a
    // settings save takes effect without a restart.
    pub base_path: Arc<RwLock<String>>,
    // Hash of the config the running Xray uses; its mutex serializes every
    // `service::apply` (DECISIONS D072).
    pub applied: Arc<Mutex<AppliedConfig>>,
    pub started_at: i64,
}

impl AppState {
    pub fn base_path(&self) -> String {
        match self.base_path.read() {
            Ok(path) => path.clone(),
            Err(poisoned) => poisoned.into_inner().clone(),
        }
    }

    pub fn set_base_path(&self, value: String) {
        match self.base_path.write() {
            Ok(mut path) => *path = value,
            Err(poisoned) => *poisoned.into_inner() = value,
        }
    }

    pub fn lock_online(&self) -> std::sync::MutexGuard<'_, OnlineState> {
        match self.online.lock() {
            Ok(guard) => guard,
            Err(poisoned) => poisoned.into_inner(),
        }
    }
}

#[derive(Debug, Default)]
pub struct OnlineState {
    pub clients: HashMap<String, OnlineUser>,
    /// email -> last sign of life (traffic delta or live connection), seconds.
    pub client_last_seen: HashMap<String, i64>,
    pub active_inbounds: Vec<String>,
    /// inbound tag -> last traffic delta timestamp (seconds), same grace window.
    pub active_inbound_last_seen: HashMap<String, i64>,
}

impl OnlineState {
    pub fn clear(&mut self) {
        self.clients.clear();
        self.client_last_seen.clear();
        self.active_inbounds.clear();
        self.active_inbound_last_seen.clear();
    }

    pub fn shrink_to_fit(&mut self) {
        self.clients.shrink_to_fit();
        self.client_last_seen.shrink_to_fit();
        self.active_inbounds.shrink_to_fit();
        self.active_inbound_last_seen.shrink_to_fit();
    }
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct TrafficPoint {
    pub ts: i64,
    pub up: i64,
    pub down: i64,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SpeedSample {
    pub up: i64,
    pub down: i64,
}

#[derive(Debug, Clone, Default)]
pub struct TrafficSpeeds {
    // Inbound tag -> bytes/second.
    pub inbounds: HashMap<String, SpeedSample>,
    // Panel client email -> bytes/second across every attachment.
    pub clients: HashMap<String, SpeedSample>,
}
