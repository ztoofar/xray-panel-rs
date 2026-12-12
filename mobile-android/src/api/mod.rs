#![allow(dead_code)]

pub mod types;
pub mod ws;

use std::collections::HashMap;
use std::sync::{Arc, RwLock};
use std::time::Duration;

use reqwest::header::{HeaderMap, HeaderValue, COOKIE, SET_COOKIE};
use reqwest::multipart::{Form, Part};
use serde::de::DeserializeOwned;
use serde_json::{json, Value};

use crate::api::types::*;
use crate::utils::{normalize_base_path, normalize_server_url};

#[derive(Debug, thiserror::Error)]
pub enum ApiError {
    #[error("网络请求失败: {0}")]
    Network(#[from] reqwest::Error),
    #[error("响应解析失败: {0}")]
    Json(#[from] serde_json::Error),
    #[error("未登录或会话已过期")]
    Unauthorized,
    #[error("{0}")]
    Server(String),
}

pub type ApiResult<T> = Result<T, ApiError>;

#[derive(Debug, Clone, Default)]
pub struct AuthSession {
    pub session_cookie: String,
    pub csrf_token: String,
    pub username: String,
}

#[derive(Clone)]
pub struct LumenApiClient {
    http: reqwest::Client,
    base_url: String,
    base_path: String,
    allow_insecure_tls: bool,
    session: Arc<RwLock<Option<AuthSession>>>,
}

impl LumenApiClient {
    pub fn new(
        server_url: &str,
        base_path: &str,
        allow_insecure_tls: bool,
        initial_session: Option<AuthSession>,
    ) -> ApiResult<Self> {
        let http = reqwest::Client::builder()
            .connect_timeout(Duration::from_secs(10))
            .timeout(Duration::from_secs(30))
            .danger_accept_invalid_certs(allow_insecure_tls)
            .build()?;

        Ok(Self {
            http,
            base_url: normalize_server_url(server_url),
            base_path: normalize_base_path(base_path),
            allow_insecure_tls,
            session: Arc::new(RwLock::new(initial_session)),
        })
    }

    pub fn base_url(&self) -> &str {
        &self.base_url
    }

    pub fn base_path(&self) -> &str {
        &self.base_path
    }

    pub fn allow_insecure_tls(&self) -> bool {
        self.allow_insecure_tls
    }

    pub fn current_session(&self) -> Option<AuthSession> {
        self.session.read().ok().and_then(|g| g.clone())
    }

    pub fn set_session(&self, sess: Option<AuthSession>) {
        if let Ok(mut g) = self.session.write() {
            *g = sess;
        }
    }

    pub fn endpoint(&self, path: &str) -> String {
        let p = if path.starts_with('/') {
            path.to_string()
        } else {
            format!("/{path}")
        };
        format!("{}{}{}", self.base_url, self.base_path, p)
    }

    pub fn ws_url(&self) -> String {
        let http_url = self.endpoint("/ws");
        if let Some(rest) = http_url.strip_prefix("https://") {
            format!("wss://{rest}")
        } else if let Some(rest) = http_url.strip_prefix("http://") {
            format!("ws://{rest}")
        } else {
            http_url
        }
    }

    fn auth_headers(&self, with_csrf: bool) -> HeaderMap {
        let mut map = HeaderMap::new();
        if let Some(sess) = self.current_session() {
            if !sess.session_cookie.is_empty() {
                let cookie_val = format!("xpanel_session={}", sess.session_cookie);
                if let Ok(v) = HeaderValue::from_str(&cookie_val) {
                    map.insert(COOKIE, v);
                }
            }
            if with_csrf && !sess.csrf_token.is_empty() {
                if let Ok(v) = HeaderValue::from_str(&sess.csrf_token) {
                    map.insert("x-csrf-token", v);
                }
            }
        }
        map
    }

    fn extract_session_cookie(headers: &HeaderMap) -> Option<String> {
        for val in headers.get_all(SET_COOKIE) {
            if let Ok(s) = val.to_str() {
                for part in s.split(';') {
                    let part = part.trim();
                    if let Some(tok) = part.strip_prefix("xpanel_session=") {
                        if !tok.is_empty() {
                            return Some(tok.to_string());
                        }
                    }
                }
            }
        }
        None
    }

    async fn check_status_and_text(resp: reqwest::Response) -> ApiResult<String> {
        let status = resp.status();
        let text = resp.text().await?;
        if status.as_u16() == 401 {
            return Err(ApiError::Unauthorized);
        }
        if !status.is_success() {
            if let Ok(v) = serde_json::from_str::<Value>(&text) {
                if let Some(msg) = v
                    .get("error")
                    .or_else(|| v.get("msg"))
                    .and_then(|s| s.as_str())
                {
                    if !msg.is_empty() {
                        return Err(ApiError::Server(msg.to_string()));
                    }
                }
            }
            return Err(ApiError::Server(format!("HTTP {}: {}", status.as_u16(), text)));
        }
        Ok(text)
    }

    async fn get_compat<T: DeserializeOwned>(&self, path: &str) -> ApiResult<T> {
        let resp = self
            .http
            .get(self.endpoint(path))
            .headers(self.auth_headers(false))
            .send()
            .await?;
        let text = Self::check_status_and_text(resp).await?;
        let parsed: CompatResp<T> = serde_json::from_str(&text)?;
        if !parsed.success {
            return Err(ApiError::Server(if parsed.msg.is_empty() {
                "操作失败".to_string()
            } else {
                parsed.msg
            }));
        }
        parsed
            .obj
            .ok_or_else(|| ApiError::Server("服务端未返回数据".to_string()))
    }

    async fn get_compat_opt<T: DeserializeOwned>(&self, path: &str) -> ApiResult<Option<T>> {
        let resp = self
            .http
            .get(self.endpoint(path))
            .headers(self.auth_headers(false))
            .send()
            .await?;
        let text = Self::check_status_and_text(resp).await?;
        let parsed: CompatResp<T> = serde_json::from_str(&text)?;
        if !parsed.success {
            return Err(ApiError::Server(if parsed.msg.is_empty() {
                "操作失败".to_string()
            } else {
                parsed.msg
            }));
        }
        Ok(parsed.obj)
    }

    async fn post_compat<T: DeserializeOwned>(&self, path: &str, body: Value) -> ApiResult<T> {
        let resp = self
            .http
            .post(self.endpoint(path))
            .headers(self.auth_headers(true))
            .json(&body)
            .send()
            .await?;
        let text = Self::check_status_and_text(resp).await?;
        let parsed: CompatResp<T> = serde_json::from_str(&text)?;
        if !parsed.success {
            return Err(ApiError::Server(if parsed.msg.is_empty() {
                "操作失败".to_string()
            } else {
                parsed.msg
            }));
        }
        parsed
            .obj
            .ok_or_else(|| ApiError::Server("服务端未返回数据".to_string()))
    }

    async fn post_compat_ok(&self, path: &str, body: Value) -> ApiResult<String> {
        let resp = self
            .http
            .post(self.endpoint(path))
            .headers(self.auth_headers(true))
            .json(&body)
            .send()
            .await?;
        let text = Self::check_status_and_text(resp).await?;
        let parsed: CompatResp<Value> = serde_json::from_str(&text)?;
        if !parsed.success {
            return Err(ApiError::Server(if parsed.msg.is_empty() {
                "操作失败".to_string()
            } else {
                parsed.msg
            }));
        }
        Ok(parsed.msg)
    }

    // ==================== 认证与健康检查 ====================

    pub async fn health(&self) -> ApiResult<HealthResp> {
        let resp = self.http.get(self.endpoint("/api/health")).send().await?;
        let text = Self::check_status_and_text(resp).await?;
        Ok(serde_json::from_str(&text)?)
    }

    pub async fn login(&self, username: &str, password: &str) -> ApiResult<AuthSession> {
        let resp = self
            .http
            .post(self.endpoint("/api/login"))
            .json(&json!({ "username": username, "password": password }))
            .send()
            .await?;
        let cookie = Self::extract_session_cookie(resp.headers()).unwrap_or_default();
        let text = Self::check_status_and_text(resp).await?;
        let body: SessionResp = serde_json::from_str(&text)?;
        if !body.authenticated || cookie.is_empty() {
            return Err(ApiError::Server("登录失败：未获取到有效会话 Cookie".to_string()));
        }
        let sess = AuthSession {
            session_cookie: cookie,
            csrf_token: body.csrf,
            username: body.username,
        };
        self.set_session(Some(sess.clone()));
        Ok(sess)
    }

    pub async fn check_session(&self) -> ApiResult<SessionResp> {
        let resp = self
            .http
            .get(self.endpoint("/api/session"))
            .headers(self.auth_headers(false))
            .send()
            .await?;
        let text = Self::check_status_and_text(resp).await?;
        let body: SessionResp = serde_json::from_str(&text)?;
        if body.authenticated {
            if let Some(mut sess) = self.current_session() {
                sess.csrf_token = body.csrf.clone();
                sess.username = body.username.clone();
                self.set_session(Some(sess));
            }
        }
        Ok(body)
    }

    pub async fn logout(&self) -> ApiResult<()> {
        let _ = self
            .http
            .post(self.endpoint("/api/logout"))
            .headers(self.auth_headers(true))
            .send()
            .await;
        self.set_session(None);
        Ok(())
    }

    // ==================== 仪表盘与系统 ====================

    pub async fn server_status(&self) -> ApiResult<ServerStatus> {
        self.get_compat("/panel/api/server/status").await
    }

    pub async fn server_logs(&self, rows: u32, source: &str, file: Option<&str>) -> ApiResult<Vec<String>> {
        let mut body = json!({ "source": source });
        if let Some(f) = file {
            if !f.is_empty() {
                body["file"] = json!(f);
            }
        }
        if source == "xray" {
            let res: XrayLogResult = self
                .post_compat(&format!("/panel/api/server/logs/{rows}"), body)
                .await?;
            Ok(res.lines)
        } else {
            self.post_compat(&format!("/panel/api/server/logs/{rows}"), body)
                .await
        }
    }

    pub async fn panel_log_files(&self) -> ApiResult<Vec<PanelLogFile>> {
        self.get_compat("/panel/api/server/panelLogFiles").await
    }

    pub async fn restart_xray(&self) -> ApiResult<String> {
        self.post_compat_ok("/panel/api/server/restartXrayService", json!({}))
            .await
    }

    pub async fn stop_xray(&self) -> ApiResult<String> {
        self.post_compat_ok("/panel/api/server/stopXrayService", json!({}))
            .await
    }

    pub async fn xray_versions(&self) -> ApiResult<Vec<String>> {
        self.get_compat("/panel/api/server/getXrayVersion").await
    }

    pub async fn install_xray(&self, version: &str) -> ApiResult<String> {
        self.post_compat_ok(
            &format!("/panel/api/server/installXray/{version}"),
            json!({}),
        )
        .await
    }

    pub async fn update_geofile(&self, file: Option<&str>) -> ApiResult<Value> {
        let path = match file {
            Some(f) if !f.is_empty() => format!("/panel/api/server/updateGeofile/{f}"),
            _ => "/panel/api/server/updateGeofile".to_string(),
        };
        self.post_compat(&path, json!({})).await
    }

    pub async fn get_config_json(&self) -> ApiResult<Value> {
        self.get_compat("/panel/api/server/getConfigJson").await
    }

    pub async fn test_xray_config(&self) -> ApiResult<Value> {
        let resp = self
            .http
            .post(self.endpoint("/api/xray/test"))
            .headers(self.auth_headers(true))
            .send()
            .await?;
        let text = Self::check_status_and_text(resp).await?;
        Ok(serde_json::from_str(&text)?)
    }

    pub async fn panel_update_check(&self) -> ApiResult<PanelUpdateCheck> {
        self.get_compat("/panel/api/server/panelUpdateCheck").await
    }

    pub async fn panel_update_run(&self) -> ApiResult<PanelUpdateRunResp> {
        self.post_compat("/panel/api/server/panelUpdate", json!({}))
            .await
    }

    // ==================== 密钥与证书工具 ====================

    pub async fn gen_uuid(&self) -> ApiResult<String> {
        self.get_compat("/panel/api/server/getNewUUID").await
    }

    pub async fn gen_x25519(&self) -> ApiResult<X25519Pair> {
        self.get_compat("/panel/api/server/getNewX25519Cert").await
    }

    pub async fn gen_mldsa65(&self) -> ApiResult<Mldsa65Pair> {
        self.get_compat("/panel/api/server/getNewmldsa65").await
    }

    pub async fn gen_mlkem768(&self) -> ApiResult<Mlkem768Pair> {
        self.get_compat("/panel/api/server/getNewmlkem768").await
    }

    pub async fn gen_vless_enc(&self) -> ApiResult<Value> {
        self.get_compat("/panel/api/server/getNewVlessEnc").await
    }

    pub async fn gen_ech_cert(&self, sni: &str) -> ApiResult<EchCertPair> {
        self.post_compat("/panel/api/server/getNewEchCert", json!({ "sni": sni }))
            .await
    }

    pub async fn get_cert_hash(&self, cert_file: &str, cert_content: &str) -> ApiResult<Vec<String>> {
        let body = if !cert_content.trim().is_empty() {
            json!({ "certContent": cert_content })
        } else {
            json!({ "certFile": cert_file })
        };
        self.post_compat("/panel/api/server/getCertHash", body).await
    }

    pub async fn get_remote_cert_hash(&self, server: &str, allow_private: bool) -> ApiResult<Vec<String>> {
        self.post_compat(
            "/panel/api/server/getRemoteCertHash",
            json!({ "server": server, "allowPrivate": allow_private }),
        )
        .await
    }

    // ==================== 入站管理 ====================

    pub async fn inbounds_list(&self) -> ApiResult<Vec<InboundView>> {
        self.get_compat("/panel/api/inbounds/list").await
    }

    pub async fn inbounds_options(&self) -> ApiResult<Vec<InboundOption>> {
        self.get_compat("/panel/api/inbounds/options").await
    }

    pub async fn inbound_add(&self, payload: Value) -> ApiResult<Value> {
        self.post_compat("/panel/api/inbounds/add", payload).await
    }

    pub async fn inbound_update(&self, id: i64, payload: Value) -> ApiResult<Value> {
        self.post_compat(&format!("/panel/api/inbounds/update/{id}"), payload)
            .await
    }

    pub async fn inbound_delete(&self, id: i64) -> ApiResult<String> {
        self.post_compat_ok(&format!("/panel/api/inbounds/del/{id}"), json!({}))
            .await
    }

    pub async fn inbound_set_enable(&self, id: i64, enable: bool) -> ApiResult<String> {
        self.post_compat_ok(
            &format!("/panel/api/inbounds/setEnable/{id}"),
            json!({ "enable": enable }),
        )
        .await
    }

    pub async fn inbound_reset_traffic(&self, id: i64) -> ApiResult<String> {
        self.post_compat_ok(&format!("/panel/api/inbounds/{id}/resetTraffic"), json!({}))
            .await
    }

    pub async fn inbounds_reset_all_traffic(&self) -> ApiResult<String> {
        self.post_compat_ok("/panel/api/inbounds/resetAllTraffics", json!({}))
            .await
    }

    pub async fn inbounds_bulk_del(&self, ids: &[i64]) -> ApiResult<Value> {
        self.post_compat("/panel/api/inbounds/bulkDel", json!({ "ids": ids }))
            .await
    }

    pub async fn inbound_import(&self, raw_json: &str) -> ApiResult<Value> {
        self.post_compat("/panel/api/inbounds/import", json!({ "data": raw_json }))
            .await
    }

    pub async fn inbound_links(&self, id: i64) -> ApiResult<Vec<String>> {
        let resp = self
            .http
            .get(self.endpoint(&format!("/api/inbounds/{id}/links")))
            .headers(self.auth_headers(false))
            .send()
            .await?;
        let text = Self::check_status_and_text(resp).await?;
        let v: Value = serde_json::from_str(&text)?;
        if let Some(arr) = v.get("links").and_then(|x| x.as_array()) {
            return Ok(arr
                .iter()
                .filter_map(|i| i.as_str().map(|s| s.to_string()))
                .collect());
        }
        if let Some(arr) = v.as_array() {
            return Ok(arr
                .iter()
                .filter_map(|i| i.as_str().map(|s| s.to_string()))
                .collect());
        }
        Ok(vec![])
    }

    pub async fn inbounds_all_links(&self) -> ApiResult<Vec<String>> {
        self.get_compat("/panel/api/inbounds/allLinks").await
    }

    pub async fn inbound_fallbacks_get(&self, id: i64) -> ApiResult<Vec<FallbackEntry>> {
        self.get_compat(&format!("/panel/api/inbounds/{id}/fallbacks"))
            .await
    }

    pub async fn inbound_fallbacks_put(&self, id: i64, fallbacks: &[FallbackEntry]) -> ApiResult<String> {
        let s = serde_json::to_string(fallbacks)?;
        self.post_compat_ok(
            &format!("/panel/api/inbounds/{id}/fallbacks"),
            json!({ "fallbacks": s }),
        )
        .await
    }

    // ==================== 客户端管理 ====================

    pub async fn clients_paged(
        &self,
        page: usize,
        page_size: usize,
        search: &str,
        filter: &str,
        group: &str,
        sort: &str,
        order: &str,
    ) -> ApiResult<PagedClientsResp> {
        let mut params = vec![
            ("page", page.to_string()),
            ("pageSize", page_size.to_string()),
        ];
        if !search.trim().is_empty() {
            params.push(("search", search.trim().to_string()));
        }
        if !filter.is_empty() && filter != "all" {
            params.push(("filter", filter.to_string()));
        }
        if !group.is_empty() && group != "all" {
            params.push(("group", group.to_string()));
        }
        if !sort.is_empty() {
            params.push(("sort", sort.to_string()));
        }
        if !order.is_empty() {
            params.push(("order", order.to_string()));
        }

        let resp = self
            .http
            .get(self.endpoint("/panel/api/clients/list/paged"))
            .headers(self.auth_headers(false))
            .query(&params)
            .send()
            .await?;
        let text = Self::check_status_and_text(resp).await?;
        let parsed: CompatResp<PagedClientsResp> = serde_json::from_str(&text)?;
        if !parsed.success {
            return Err(ApiError::Server(parsed.msg));
        }
        parsed
            .obj
            .ok_or_else(|| ApiError::Server("无客户端数据".to_string()))
    }

    pub async fn client_add(&self, payload: Value) -> ApiResult<Value> {
        self.post_compat("/panel/api/clients/add", payload).await
    }

    pub async fn client_update(&self, email: &str, payload: Value) -> ApiResult<Value> {
        self.post_compat(&format!("/panel/api/clients/update/{email}"), payload)
            .await
    }

    pub async fn client_delete(&self, email: &str) -> ApiResult<String> {
        self.post_compat_ok(&format!("/panel/api/clients/del/{email}"), json!({}))
            .await
    }

    pub async fn client_reset_traffic(&self, email: &str) -> ApiResult<String> {
        self.post_compat_ok(
            &format!("/panel/api/clients/resetTraffic/{email}"),
            json!({}),
        )
        .await
    }

    pub async fn clients_bulk_create(&self, items: Value) -> ApiResult<Value> {
        self.post_compat("/panel/api/clients/bulkCreate", items)
            .await
    }

    pub async fn clients_bulk_enable(&self, emails: &[String]) -> ApiResult<Value> {
        self.post_compat("/panel/api/clients/bulkEnable", json!({ "emails": emails }))
            .await
    }

    pub async fn clients_bulk_disable(&self, emails: &[String]) -> ApiResult<Value> {
        self.post_compat("/panel/api/clients/bulkDisable", json!({ "emails": emails }))
            .await
    }

    pub async fn clients_bulk_del(&self, emails: &[String]) -> ApiResult<Value> {
        self.post_compat("/panel/api/clients/bulkDel", json!({ "emails": emails }))
            .await
    }

    pub async fn clients_bulk_adjust(
        &self,
        emails: &[String],
        add_days: i64,
        add_bytes: i64,
    ) -> ApiResult<Value> {
        self.post_compat(
            "/panel/api/clients/bulkAdjust",
            json!({ "emails": emails, "addDays": add_days, "addBytes": add_bytes }),
        )
        .await
    }

    pub async fn clients_del_depleted(&self) -> ApiResult<Value> {
        self.post_compat("/panel/api/clients/delDepleted", json!({}))
            .await
    }

    pub async fn clients_del_orphans(&self) -> ApiResult<Value> {
        self.post_compat("/panel/api/clients/delOrphans", json!({}))
            .await
    }

    pub async fn clients_export(&self) -> ApiResult<Value> {
        self.get_compat("/panel/api/clients/export").await
    }

    pub async fn clients_import(&self, raw_json: &str) -> ApiResult<Value> {
        self.post_compat("/panel/api/clients/import", json!({ "data": raw_json }))
            .await
    }

    pub async fn client_sub_links(&self, sub_id: &str) -> ApiResult<Vec<String>> {
        self.get_compat(&format!("/panel/api/clients/subLinks/{sub_id}"))
            .await
    }

    pub async fn clients_online_ips(&self) -> ApiResult<HashMap<String, Vec<String>>> {
        self.post_compat("/panel/api/clients/onlineIps", json!({}))
            .await
    }

    pub async fn ip_location(&self, ip: &str) -> ApiResult<IpLocationResp> {
        self.post_compat("/panel/api/clients/ipLocation", json!({ "ip": ip }))
            .await
    }

    pub async fn client_traffic_monthly(&self, email: &str) -> ApiResult<MonthlyTrafficResp> {
        self.post_compat("/panel/api/clients/trafficMonthly", json!({ "email": email }))
            .await
    }

    // ==================== Xray / 出站 / 路由 / DNS / 订阅 / Geodata ====================

    pub async fn xray_config_bundle(&self) -> ApiResult<XrayConfigBundle> {
        let raw_str: String = self.get_compat("/panel/api/xray/").await?;
        let bundle: XrayConfigBundle = serde_json::from_str(&raw_str)?;
        Ok(bundle)
    }

    pub async fn xray_update(&self, xray_setting: &Value, outbound_test_url: Option<&str>) -> ApiResult<String> {
        let mut body = json!({
            "xraySetting": serde_json::to_string(xray_setting)?,
        });
        if let Some(u) = outbound_test_url {
            body["outboundTestUrl"] = json!(u);
        }
        self.post_compat_ok("/panel/api/xray/update", body).await
    }

    pub async fn outbounds_traffic(&self, month: Option<&str>) -> ApiResult<Vec<OutboundTrafficItem>> {
        let path = match month {
            Some(m) if !m.is_empty() => format!("/panel/api/xray/getOutboundsTraffic?month={m}"),
            _ => "/panel/api/xray/getOutboundsTraffic".to_string(),
        };
        self.get_compat(&path).await
    }

    pub async fn reset_outbound_traffic(&self, tag: Option<&str>) -> ApiResult<String> {
        let body = match tag {
            Some(t) => json!({ "tag": t }),
            None => json!({ "tag": "-alltags-" }),
        };
        self.post_compat_ok("/panel/api/xray/resetOutboundsTraffic", body)
            .await
    }

    pub async fn set_outbound_limit(&self, tag: &str, total: i64, enabled: bool) -> ApiResult<Value> {
        self.post_compat(
            "/panel/api/xray/setOutboundLimit",
            json!({ "tag": tag, "total": total, "enabled": enabled }),
        )
        .await
    }

    pub async fn outbound_check_status(&self) -> ApiResult<OutboundCheckStatus> {
        self.get_compat("/panel/api/xray/outboundCheckStatus").await
    }

    pub async fn test_outbounds(&self, outbounds: &Value, mode: &str) -> ApiResult<Vec<OutboundTestResult>> {
        self.post_compat(
            "/panel/api/xray/testOutbounds",
            json!({
                "outbounds": serde_json::to_string(outbounds)?,
                "mode": mode,
            }),
        )
        .await
    }

    pub async fn outbound_subs_list(&self) -> ApiResult<Vec<OutboundSubView>> {
        self.get_compat("/panel/api/xray/outbound-subs").await
    }

    pub async fn outbound_sub_create(&self, payload: Value) -> ApiResult<OutboundSubView> {
        self.post_compat("/panel/api/xray/outbound-subs", payload)
            .await
    }

    pub async fn outbound_sub_update(&self, id: i64, payload: Value) -> ApiResult<String> {
        self.post_compat_ok(&format!("/panel/api/xray/outbound-subs/{id}"), payload)
            .await
    }

    pub async fn outbound_sub_delete(&self, id: i64) -> ApiResult<String> {
        self.post_compat_ok(&format!("/panel/api/xray/outbound-subs/{id}/del"), json!({}))
            .await
    }

    pub async fn outbound_sub_refresh(&self, id: i64) -> ApiResult<Vec<Value>> {
        self.post_compat(
            &format!("/panel/api/xray/outbound-subs/{id}/refresh"),
            json!({}),
        )
        .await
    }

    pub async fn outbound_sub_move(&self, id: i64, dir: &str) -> ApiResult<String> {
        self.post_compat_ok(
            &format!("/panel/api/xray/outbound-subs/{id}/move"),
            json!({ "dir": dir }),
        )
        .await
    }

    pub async fn balancer_status(&self, tags: &[String]) -> ApiResult<HashMap<String, BalancerStatusItem>> {
        self.post_compat(
            "/panel/api/xray/balancerStatus",
            json!({ "tags": tags.join(",") }),
        )
        .await
    }

    pub async fn balancer_override(&self, tag: &str, target: &str) -> ApiResult<String> {
        self.post_compat_ok(
            "/panel/api/xray/balancerOverride",
            json!({ "tag": tag, "target": target }),
        )
        .await
    }

    pub async fn geodata_files(&self) -> ApiResult<Vec<GeodataFileInfo>> {
        self.get_compat("/panel/api/xray/geodata/files").await
    }

    pub async fn geodata_categories(&self, file: &str, q: &str) -> ApiResult<GeodataCategoriesResp> {
        let resp = self
            .http
            .get(self.endpoint("/panel/api/xray/geodata/categories"))
            .headers(self.auth_headers(false))
            .query(&[("file", file), ("q", q), ("limit", "100")])
            .send()
            .await?;
        let text = Self::check_status_and_text(resp).await?;
        let parsed: CompatResp<GeodataCategoriesResp> = serde_json::from_str(&text)?;
        if !parsed.success {
            return Err(ApiError::Server(parsed.msg));
        }
        parsed
            .obj
            .ok_or_else(|| ApiError::Server("无 Geodata 分类".to_string()))
    }

    pub async fn geodata_entries(&self, file: &str, code: &str, q: &str) -> ApiResult<GeodataEntriesResp> {
        let resp = self
            .http
            .get(self.endpoint("/panel/api/xray/geodata/entries"))
            .headers(self.auth_headers(false))
            .query(&[("file", file), ("code", code), ("q", q), ("limit", "200")])
            .send()
            .await?;
        let text = Self::check_status_and_text(resp).await?;
        let parsed: CompatResp<GeodataEntriesResp> = serde_json::from_str(&text)?;
        if !parsed.success {
            return Err(ApiError::Server(parsed.msg));
        }
        parsed
            .obj
            .ok_or_else(|| ApiError::Server("无 Geodata 条目".to_string()))
    }

    pub async fn geodata_validate(&self, kind: &str, tokens: &str) -> ApiResult<Vec<GeodataValidateIssue>> {
        self.post_compat(
            "/panel/api/xray/geodata/validate",
            json!({ "kind": kind, "tokens": tokens }),
        )
        .await
    }

    // ==================== 设置与备份 ====================

    pub async fn settings_all(&self) -> ApiResult<Value> {
        self.post_compat("/panel/api/setting/all", json!({})).await
    }

    pub async fn settings_update(&self, payload: Value) -> ApiResult<String> {
        self.post_compat_ok("/panel/api/setting/update", payload)
            .await
    }

    pub async fn settings_factory_defaults(&self) -> ApiResult<Value> {
        self.post_compat("/panel/api/setting/factoryDefaults", json!({}))
            .await
    }

    pub async fn update_user(
        &self,
        old_username: &str,
        old_password: &str,
        new_username: &str,
        new_password: &str,
    ) -> ApiResult<String> {
        self.post_compat_ok(
            "/panel/api/setting/updateUser",
            json!({
                "oldUsername": old_username,
                "oldPassword": old_password,
                "newUsername": new_username,
                "newPassword": new_password,
            }),
        )
        .await
    }

    pub async fn restart_panel(&self) -> ApiResult<String> {
        self.post_compat_ok("/panel/api/setting/restartPanel", json!({}))
            .await
    }

    pub async fn download_db(&self) -> ApiResult<Vec<u8>> {
        let resp = self
            .http
            .get(self.endpoint("/panel/api/server/getDb"))
            .headers(self.auth_headers(false))
            .send()
            .await?;
        if !resp.status().is_success() {
            return Err(ApiError::Server(format!("下载数据库失败: HTTP {}", resp.status())));
        }
        Ok(resp.bytes().await?.to_vec())
    }

    pub async fn import_db(&self, filename: String, bytes: Vec<u8>) -> ApiResult<Value> {
        let part = Part::bytes(bytes).file_name(filename);
        let form = Form::new().part("db", part);
        let resp = self
            .http
            .post(self.endpoint("/panel/api/server/importDB"))
            .headers(self.auth_headers(true))
            .multipart(form)
            .send()
            .await?;
        let text = Self::check_status_and_text(resp).await?;
        let parsed: CompatResp<Value> = serde_json::from_str(&text)?;
        if !parsed.success {
            return Err(ApiError::Server(parsed.msg));
        }
        Ok(parsed.obj.unwrap_or(Value::Null))
    }

    #[allow(dead_code)]
    pub async fn get_compat_optional_value(&self, path: &str) -> ApiResult<Option<Value>> {
        self.get_compat_opt(path).await
    }
}
