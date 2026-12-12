#![allow(dead_code)]

use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::collections::HashMap;

/// 3x-ui 兼容响应包装
#[derive(Debug, Clone, Deserialize)]
pub struct CompatResp<T> {
    pub success: bool,
    #[serde(default)]
    pub msg: String,
    pub obj: Option<T>,
}

/// /api/health
#[derive(Debug, Clone, Deserialize)]
pub struct HealthResp {
    pub ok: bool,
    #[serde(default)]
    pub name: String,
    #[serde(default)]
    pub version: String,
}

/// /api/login & /api/session
#[derive(Debug, Clone, Deserialize)]
pub struct SessionResp {
    #[serde(default)]
    pub authenticated: bool,
    #[serde(default)]
    pub username: String,
    #[serde(default)]
    pub csrf: String,
}

/// WebSocket /ws 推送帧
#[derive(Debug, Clone, Deserialize, Default)]
pub struct WsFrame {
    #[serde(rename = "type", default)]
    pub msg_type: String,
    #[serde(default)]
    pub payload: TrafficWsPayload,
    #[serde(default)]
    pub time: i64,
}

#[derive(Debug, Clone, Deserialize, Default, PartialEq)]
pub struct SpeedPair {
    #[serde(default)]
    pub up: f64,
    #[serde(default)]
    pub down: f64,
}

#[derive(Debug, Clone, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct TrafficWsPayload {
    #[serde(default)]
    pub inbounds: HashMap<String, SpeedPair>,
    #[serde(default)]
    pub clients: HashMap<String, SpeedPair>,
    #[serde(default)]
    pub online_clients: Vec<String>,
    #[serde(default)]
    pub last_online_map: HashMap<String, i64>,
    #[serde(default)]
    pub interval_ms: u64,
}

/// /panel/api/server/status
#[derive(Debug, Clone, Deserialize, Default, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct ServerStatus {
    #[serde(default)]
    pub cpu: f64,
    #[serde(default)]
    pub cpu_cores: u32,
    #[serde(default)]
    pub logical_pro: u32,
    #[serde(default)]
    pub cpu_speed_mhz: f64,
    #[serde(default)]
    pub loads: Vec<f64>,
    #[serde(default)]
    pub mem: UsagePair,
    #[serde(default)]
    pub swap: UsagePair,
    #[serde(default)]
    pub disk: UsagePair,
    #[serde(rename = "netIO", default)]
    pub net_io: NetIo,
    #[serde(default)]
    pub net_traffic: NetTraffic,
    #[serde(default)]
    pub tcp_count: u64,
    #[serde(default)]
    pub udp_count: u64,
    #[serde(rename = "publicIP", default)]
    pub public_ip: PublicIp,
    #[serde(default)]
    pub uptime: u64,
    #[serde(default)]
    pub app_uptime: u64,
    #[serde(default)]
    pub app_stats: AppStats,
    #[serde(default)]
    pub xray: XrayRuntimeStatus,
}

#[derive(Debug, Clone, Deserialize, Default, PartialEq)]
pub struct UsagePair {
    #[serde(default)]
    pub current: u64,
    #[serde(default)]
    pub total: u64,
}

#[derive(Debug, Clone, Deserialize, Default, PartialEq)]
pub struct NetIo {
    #[serde(default)]
    pub up: f64,
    #[serde(default)]
    pub down: f64,
}

#[derive(Debug, Clone, Deserialize, Default, PartialEq)]
pub struct NetTraffic {
    #[serde(default)]
    pub sent: u64,
    #[serde(default)]
    pub recv: u64,
}

#[derive(Debug, Clone, Deserialize, Default, PartialEq)]
pub struct PublicIp {
    #[serde(default)]
    pub ipv4: String,
    #[serde(default)]
    pub ipv6: String,
}

#[derive(Debug, Clone, Deserialize, Default, PartialEq)]
pub struct AppStats {
    #[serde(default)]
    pub threads: u64,
    #[serde(default)]
    pub mem: u64,
    #[serde(default)]
    pub uptime: u64,
}

#[derive(Debug, Clone, Deserialize, Default, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct XrayRuntimeStatus {
    #[serde(default)]
    pub state: String,
    #[serde(default)]
    pub error_msg: String,
    #[serde(default)]
    pub version: String,
    #[serde(default)]
    pub color: String,
}

#[derive(Debug, Clone, Deserialize, Default, PartialEq)]
pub struct PanelLogFile {
    #[serde(default)]
    pub name: String,
    #[serde(default)]
    pub date: String,
    #[serde(default)]
    pub size: u64,
}

#[derive(Debug, Clone, Deserialize, Default)]
pub struct XrayLogResult {
    #[serde(default)]
    pub kind: String,
    #[serde(default)]
    pub configured: bool,
    #[serde(default)]
    pub path: Option<String>,
    #[serde(default)]
    pub exists: bool,
    #[serde(default)]
    pub lines: Vec<String>,
}

/// 入站视图
#[derive(Debug, Clone, Serialize, Deserialize, Default, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct InboundView {
    #[serde(default)]
    pub id: i64,
    #[serde(default)]
    pub up: i64,
    #[serde(default)]
    pub down: i64,
    #[serde(default)]
    pub total: i64,
    #[serde(default)]
    pub remark: String,
    #[serde(default)]
    pub enable: bool,
    #[serde(default)]
    pub expiry_time: i64,
    #[serde(default)]
    pub traffic_reset: String,
    #[serde(default)]
    pub traffic_reset_day: i64,
    #[serde(default)]
    pub listen: String,
    #[serde(default)]
    pub port: i64,
    #[serde(default)]
    pub protocol: String,
    #[serde(default)]
    pub settings: String,
    #[serde(default)]
    pub stream_settings: String,
    #[serde(default)]
    pub tag: String,
    #[serde(default)]
    pub sniffing: String,
    #[serde(default)]
    pub client_stats: Vec<InboundClientStat>,
    #[serde(default)]
    pub share_addr_strategy: String,
    #[serde(default)]
    pub share_addr: String,
    #[serde(default)]
    pub disable_flow: bool,
    #[serde(default)]
    pub sub_sort_index: i64,
    #[serde(default)]
    pub exclude_from_sub: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize, Default, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct InboundClientStat {
    #[serde(default)]
    pub id: i64,
    #[serde(default)]
    pub inbound_id: i64,
    #[serde(default)]
    pub enable: bool,
    #[serde(default)]
    pub email: String,
    #[serde(default)]
    pub up: i64,
    #[serde(default)]
    pub down: i64,
    #[serde(default)]
    pub expiry_time: i64,
    #[serde(default)]
    pub total: i64,
    #[serde(default)]
    pub reset: i64,
}

#[derive(Debug, Clone, Serialize, Deserialize, Default, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct InboundOption {
    #[serde(default)]
    pub id: i64,
    #[serde(default)]
    pub remark: String,
    #[serde(default)]
    pub tag: String,
    #[serde(default)]
    pub protocol: String,
    #[serde(default)]
    pub port: i64,
    #[serde(default)]
    pub enable: bool,
    #[serde(default)]
    pub network: String,
    #[serde(default)]
    pub security: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, Default, PartialEq)]
pub struct FallbackEntry {
    #[serde(default)]
    pub name: String,
    #[serde(default)]
    pub alpn: String,
    #[serde(default)]
    pub path: String,
    #[serde(default)]
    pub dest: String,
    #[serde(default)]
    pub xver: i64,
}

/// 客户端记录
#[derive(Debug, Clone, Serialize, Deserialize, Default, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct ClientRecord {
    #[serde(default)]
    pub id: i64,
    #[serde(default)]
    pub email: String,
    #[serde(default)]
    pub enable: bool,
    #[serde(rename = "totalGB", default)]
    pub total_gb: i64,
    #[serde(default)]
    pub expiry_time: i64,
    #[serde(default)]
    pub limit_ip: i64,
    #[serde(default)]
    pub limit_hwid: i64,
    #[serde(default)]
    pub sub_id: String,
    #[serde(default)]
    pub comment: String,
    #[serde(default)]
    pub group: String,
    #[serde(default)]
    pub reset: i64,
    #[serde(default)]
    pub inbound_ids: Vec<i64>,
    #[serde(default)]
    pub traffic: ClientTrafficInfo,
    #[serde(default)]
    pub uuid: Option<String>,
    #[serde(default)]
    pub password: Option<String>,
    #[serde(default)]
    pub flow: Option<String>,
    #[serde(default)]
    pub auth: Option<String>,
    #[serde(default)]
    pub private_key: Option<String>,
    #[serde(default)]
    pub public_key: Option<String>,
    #[serde(default)]
    pub pre_shared_key: Option<String>,
    #[serde(rename = "allowedIPs", default)]
    pub allowed_ips: Option<String>,
    #[serde(default)]
    pub keep_alive: Option<i64>,
}

#[derive(Debug, Clone, Serialize, Deserialize, Default, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct ClientTrafficInfo {
    #[serde(default)]
    pub up: i64,
    #[serde(default)]
    pub down: i64,
    #[serde(default)]
    pub up_speed: f64,
    #[serde(default)]
    pub down_speed: f64,
    #[serde(default)]
    pub total: i64,
    #[serde(default)]
    pub expiry_time: i64,
    #[serde(default)]
    pub enable: bool,
    #[serde(default)]
    pub last_online: i64,
}

#[derive(Debug, Clone, Deserialize, Default, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct PagedClientsResp {
    #[serde(default)]
    pub items: Vec<ClientRecord>,
    #[serde(default)]
    pub total: usize,
    #[serde(default)]
    pub filtered: usize,
    #[serde(default)]
    pub page: usize,
    #[serde(default)]
    pub page_size: usize,
    #[serde(default)]
    pub summary: ClientSummary,
    #[serde(default)]
    pub groups: Vec<String>,
}

#[derive(Debug, Clone, Deserialize, Default, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct ClientSummary {
    #[serde(default)]
    pub total: usize,
    #[serde(default)]
    pub active: usize,
    #[serde(default)]
    pub online_count: usize,
    #[serde(default)]
    pub depleted_count: usize,
    #[serde(default)]
    pub expiring_count: usize,
    #[serde(default)]
    pub deactive_count: usize,
    #[serde(default)]
    pub online: Vec<String>,
}

#[derive(Debug, Clone, Deserialize, Default, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct IpLocationResp {
    #[serde(default)]
    pub ip: String,
    #[serde(default)]
    pub provider: String,
    #[serde(default)]
    pub country: String,
    #[serde(default)]
    pub region: String,
    #[serde(default)]
    pub city: String,
    #[serde(default)]
    pub isp: String,
}

#[derive(Debug, Clone, Deserialize, Default, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct MonthlyTrafficResp {
    #[serde(default)]
    pub current_month: String,
    #[serde(default)]
    pub months: Vec<MonthlyTrafficItem>,
}

#[derive(Debug, Clone, Deserialize, Default, PartialEq)]
pub struct MonthlyTrafficItem {
    #[serde(default)]
    pub month: String,
    #[serde(default)]
    pub up: i64,
    #[serde(default)]
    pub down: i64,
}

/// Xray 配置与出站/路由/DNS
#[derive(Debug, Clone, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct XrayConfigBundle {
    #[serde(default)]
    pub xray_setting: Value,
    #[serde(default)]
    pub inbound_tags: Vec<String>,
    #[serde(default)]
    pub outbound_test_url: String,
    #[serde(default)]
    pub subscription_outbounds: Vec<Value>,
    #[serde(default)]
    pub subscription_outbound_tags: Vec<String>,
}

#[derive(Debug, Clone, Deserialize, Default, PartialEq)]
pub struct OutboundTrafficItem {
    #[serde(default)]
    pub tag: String,
    #[serde(default)]
    pub up: i64,
    #[serde(default)]
    pub down: i64,
    #[serde(default)]
    pub total: i64,
    #[serde(default)]
    pub enabled: bool,
}

#[derive(Debug, Clone, Deserialize, Default, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct OutboundTestResult {
    #[serde(default)]
    pub tag: String,
    #[serde(default)]
    pub success: bool,
    #[serde(default)]
    pub mode: String,
    #[serde(default)]
    pub delay: Option<i64>,
    #[serde(default)]
    pub error: Option<String>,
}

#[derive(Debug, Clone, Deserialize, Default, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct OutboundCheckStatus {
    #[serde(default)]
    pub checked_at: i64,
    #[serde(default)]
    pub results: Vec<OutboundCheckItem>,
}

#[derive(Debug, Clone, Deserialize, Default, PartialEq)]
pub struct OutboundCheckItem {
    #[serde(default)]
    pub tag: String,
    #[serde(default)]
    pub success: bool,
    #[serde(default)]
    pub delay: Option<i64>,
    #[serde(default)]
    pub error: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, Default, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct OutboundSubView {
    #[serde(default)]
    pub id: i64,
    #[serde(default)]
    pub remark: String,
    #[serde(default)]
    pub url: String,
    #[serde(default)]
    pub enabled: bool,
    #[serde(default)]
    pub allow_private: bool,
    #[serde(default)]
    pub allow_insecure: bool,
    #[serde(default)]
    pub user_agent: String,
    #[serde(default)]
    pub proxy_url: String,
    #[serde(default)]
    pub tag_prefix: String,
    #[serde(default)]
    pub update_interval: i64,
    #[serde(default)]
    pub priority: i64,
    #[serde(default)]
    pub prepend: bool,
    #[serde(default)]
    pub last_updated: i64,
    #[serde(default)]
    pub last_error: String,
    #[serde(default)]
    pub outbound_count: i64,
}

#[derive(Debug, Clone, Deserialize, Default, PartialEq)]
pub struct BalancerStatusItem {
    #[serde(default)]
    pub tag: String,
    #[serde(default)]
    pub running: bool,
    #[serde(rename = "override", default)]
    pub override_target: String,
    #[serde(default)]
    pub selected: Vec<String>,
}

/// Geodata
#[derive(Debug, Clone, Deserialize, Default, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct GeodataFileInfo {
    #[serde(default)]
    pub name: String,
    #[serde(default)]
    pub kind: String,
    #[serde(default)]
    pub size: u64,
    #[serde(default)]
    pub modified_at: i64,
    #[serde(default)]
    pub categories: usize,
    #[serde(default)]
    pub error: Option<String>,
}

#[derive(Debug, Clone, Deserialize, Default, PartialEq)]
pub struct GeodataCategoriesResp {
    #[serde(default)]
    pub total: usize,
    #[serde(default)]
    pub items: Vec<GeodataCategoryItem>,
}

#[derive(Debug, Clone, Deserialize, Default, PartialEq)]
pub struct GeodataCategoryItem {
    #[serde(default)]
    pub code: String,
    #[serde(default)]
    pub entries: usize,
    #[serde(default)]
    pub attributes: Vec<String>,
}

#[derive(Debug, Clone, Deserialize, Default, PartialEq)]
pub struct GeodataEntriesResp {
    #[serde(default)]
    pub total: usize,
    #[serde(default)]
    pub items: Vec<GeodataEntryItem>,
}

#[derive(Debug, Clone, Deserialize, Default, PartialEq)]
pub struct GeodataEntryItem {
    #[serde(default)]
    pub kind: String,
    #[serde(default)]
    pub value: String,
}

#[derive(Debug, Clone, Deserialize, Default, PartialEq)]
pub struct GeodataValidateIssue {
    #[serde(default)]
    pub token: String,
    #[serde(default)]
    pub reason: String,
}

/// 面板更新
#[derive(Debug, Clone, Deserialize, Default, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct PanelUpdateCheck {
    #[serde(default)]
    pub current: String,
    #[serde(default)]
    pub latest: String,
    #[serde(default)]
    pub tag: String,
    #[serde(default)]
    pub update_available: bool,
    #[serde(default)]
    pub release_url: String,
    #[serde(default)]
    pub published_at: String,
}

#[derive(Debug, Clone, Deserialize, Default, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct PanelUpdateRunResp {
    #[serde(default)]
    pub current: String,
    #[serde(default)]
    pub latest: String,
    #[serde(default)]
    pub restarting: bool,
    #[serde(default)]
    pub restart_required: bool,
}

/// 密钥/证书生成返回
#[derive(Debug, Clone, Deserialize, Default, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct X25519Pair {
    #[serde(default)]
    pub private_key: String,
    #[serde(default)]
    pub public_key: String,
}

#[derive(Debug, Clone, Deserialize, Default, PartialEq)]
pub struct Mldsa65Pair {
    #[serde(default)]
    pub seed: String,
    #[serde(default)]
    pub verify: String,
}

#[derive(Debug, Clone, Deserialize, Default, PartialEq)]
pub struct Mlkem768Pair {
    #[serde(default)]
    pub seed: String,
    #[serde(default)]
    pub client: String,
}

#[derive(Debug, Clone, Deserialize, Default, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct EchCertPair {
    #[serde(default)]
    pub ech_config_list: String,
    #[serde(default)]
    pub ech_server_keys: String,
}
