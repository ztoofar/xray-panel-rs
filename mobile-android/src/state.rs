use std::collections::{HashMap, VecDeque};

use dioxus::prelude::*;

use crate::api::types::{ServerStatus, SpeedPair, TrafficWsPayload};
use crate::api::LumenApiClient;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AppTab {
    Dashboard,
    Inbounds,
    Clients,
    Outbounds,
    Routing,
    XrayTools,
    Settings,
}

impl AppTab {
    pub fn title(&self) -> &'static str {
        match self {
            AppTab::Dashboard => "仪表盘",
            AppTab::Inbounds => "入站",
            AppTab::Clients => "客户端",
            AppTab::Outbounds => "出站",
            AppTab::Routing => "路由",
            AppTab::XrayTools => "Xray",
            AppTab::Settings => "设置",
        }
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct ToastMsg {
    pub id: u64,
    pub text: String,
    pub is_error: bool,
}

#[derive(Debug, Clone, Default, PartialEq)]
pub struct TrafficPoint {
    pub up: f64,
    pub down: f64,
}

#[derive(Clone, Copy, PartialEq)]
pub struct AppCtx {
    pub client: Signal<Option<LumenApiClient>>,
    pub username: Signal<String>,
    pub server_label: Signal<String>,
    pub active_tab: Signal<AppTab>,
    pub toasts: Signal<Vec<ToastMsg>>,
    pub next_toast_id: Signal<u64>,
    pub server_status: Signal<Option<ServerStatus>>,
    pub ws_connected: Signal<bool>,
    pub total_up_speed: Signal<f64>,
    pub total_down_speed: Signal<f64>,
    pub speed_history: Signal<VecDeque<TrafficPoint>>,
    pub online_clients: Signal<Vec<String>>,
    pub inbound_speeds: Signal<HashMap<String, SpeedPair>>,
    pub client_speeds: Signal<HashMap<String, SpeedPair>>,
    pub qr_modal: Signal<Option<(String, String)>>, // (title, content)
}

impl AppCtx {
    pub fn new() -> Self {
        Self {
            client: use_signal(|| None),
            username: use_signal(String::new),
            server_label: use_signal(String::new),
            active_tab: use_signal(|| AppTab::Dashboard),
            toasts: use_signal(Vec::new),
            next_toast_id: use_signal(|| 1),
            server_status: use_signal(|| None),
            ws_connected: use_signal(|| false),
            total_up_speed: use_signal(|| 0.0),
            total_down_speed: use_signal(|| 0.0),
            speed_history: use_signal(|| VecDeque::with_capacity(40)),
            online_clients: use_signal(Vec::new),
            inbound_speeds: use_signal(HashMap::new),
            client_speeds: use_signal(HashMap::new),
            qr_modal: use_signal(|| None),
        }
    }

    pub fn api(&self) -> Option<LumenApiClient> {
        (self.client)()
    }

    pub fn toast_ok(&mut self, text: impl Into<String>) {
        self.push_toast(text.into(), false);
    }

    pub fn toast_err(&mut self, text: impl Into<String>) {
        self.push_toast(text.into(), true);
    }

    fn push_toast(&mut self, text: String, is_error: bool) {
        let id = (self.next_toast_id)();
        self.next_toast_id.set(id + 1);
        self.toasts.write().push(ToastMsg { id, text, is_error });
        let mut toasts_sig = self.toasts;
        spawn(async move {
            tokio::time::sleep(std::time::Duration::from_secs(3)).await;
            toasts_sig.write().retain(|t| t.id != id);
        });
    }

    pub fn apply_ws_payload(&mut self, payload: TrafficWsPayload) {
        let mut up = 0.0;
        let mut down = 0.0;
        for sp in payload.inbounds.values() {
            up += sp.up;
            down += sp.down;
        }
        self.ws_connected.set(true);
        self.total_up_speed.set(up);
        self.total_down_speed.set(down);
        self.online_clients.set(payload.online_clients);
        self.inbound_speeds.set(payload.inbounds);
        self.client_speeds.set(payload.clients);

        let mut hist = self.speed_history.write();
        if hist.len() >= 36 {
            hist.pop_front();
        }
        hist.push_back(TrafficPoint { up, down });
    }

    pub fn show_qr(&mut self, title: impl Into<String>, content: impl Into<String>) {
        self.qr_modal.set(Some((title.into(), content.into())));
    }
}
