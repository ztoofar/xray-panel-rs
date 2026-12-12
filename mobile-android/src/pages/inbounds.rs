use dioxus::prelude::*;
use serde_json::{json, Value};

use crate::api::types::{FallbackEntry, InboundView};
use crate::state::AppCtx;
use crate::utils::{format_bytes, format_speed};

const INBOUND_PROTOCOLS: &[&str] = &[
    "vless",
    "vmess",
    "trojan",
    "shadowsocks",
    "http",
    "mixed",
    "wireguard",
    "hysteria",
    "tunnel",
    "tun",
    "masque",
];

const NETWORKS: &[&str] = &["raw", "ws", "grpc", "httpupgrade", "xhttp", "kcp"];

#[derive(Debug, Clone, Default)]
struct InboundFormState {
    editing_id: Option<i64>,
    remark: String,
    protocol: String,
    listen: String,
    port: String,
    enable: bool,
    total_gb: String,
    traffic_reset: String,
    share_addr_strategy: String,
    share_addr: String,
    // 协议专属常用字段
    decryption: String,
    ss_method: String,
    ss_password: String,
    ss_network: String,
    http_user: String,
    http_pass: String,
    wg_secret_key: String,
    wg_mtu: String,
    tunnel_address: String,
    tunnel_port: String,
    tunnel_network: String,
    tun_name: String,
    tun_mtu: String,
    // 传输层
    network: String,
    ws_path: String,
    ws_host: String,
    grpc_service: String,
    xhttp_path: String,
    xhttp_host: String,
    xhttp_mode: String,
    // 安全层
    security: String, // none | tls | reality
    tls_server_name: String,
    tls_cert_file: String,
    tls_key_file: String,
    tls_alpn: String,
    reality_dest: String,
    reality_server_names: String,
    reality_private_key: String,
    reality_public_key: String,
    reality_short_ids: String,
    // Sniffing & Sockopt
    sniff_enabled: bool,
    sniff_dest_override: String,
    sockopt_tfo: bool,
    sockopt_tproxy: String,
    // 高级 JSON 覆盖（可选）
    advanced_json_mode: bool,
    raw_settings: String,
    raw_stream: String,
    raw_sniffing: String,
}

impl InboundFormState {
    fn new_default() -> Self {
        Self {
            protocol: "vless".to_string(),
            port: "443".to_string(),
            enable: true,
            total_gb: "0".to_string(),
            traffic_reset: "never".to_string(),
            share_addr_strategy: "node".to_string(),
            decryption: "none".to_string(),
            ss_method: "2022-blake3-aes-128-gcm".to_string(),
            ss_network: "tcp,udp".to_string(),
            wg_mtu: "1420".to_string(),
            tunnel_network: "tcp,udp".to_string(),
            tun_name: "xray0".to_string(),
            tun_mtu: "1500".to_string(),
            network: "raw".to_string(),
            ws_path: "/".to_string(),
            xhttp_path: "/".to_string(),
            xhttp_mode: "auto".to_string(),
            security: "reality".to_string(),
            reality_dest: "www.microsoft.com:443".to_string(),
            reality_server_names: "www.microsoft.com".to_string(),
            reality_short_ids: "1234abcd".to_string(),
            sniff_enabled: true,
            sniff_dest_override: "http,tls,quic".to_string(),
            sockopt_tproxy: "off".to_string(),
            ..Default::default()
        }
    }

    fn from_view(v: &InboundView) -> Self {
        let mut s = Self::new_default();
        s.editing_id = Some(v.id);
        s.remark = v.remark.clone();
        s.protocol = v.protocol.clone();
        s.listen = v.listen.clone();
        s.port = v.port.to_string();
        s.enable = v.enable;
        s.total_gb = (v.total / (1024 * 1024 * 1024)).to_string();
        s.traffic_reset = if v.traffic_reset.is_empty() {
            "never".to_string()
        } else {
            v.traffic_reset.clone()
        };
        s.share_addr_strategy = if v.share_addr_strategy.is_empty() {
            "node".to_string()
        } else {
            v.share_addr_strategy.clone()
        };
        s.share_addr = v.share_addr.clone();
        s.raw_settings = v.settings.clone();
        s.raw_stream = v.stream_settings.clone();
        s.raw_sniffing = v.sniffing.clone();

        if let Ok(sv) = serde_json::from_str::<Value>(&v.settings) {
            if let Some(d) = sv.get("decryption").and_then(|x| x.as_str()) {
                s.decryption = d.to_string();
            }
            if let Some(m) = sv.get("method").and_then(|x| x.as_str()) {
                s.ss_method = m.to_string();
            }
            if let Some(p) = sv.get("password").and_then(|x| x.as_str()) {
                s.ss_password = p.to_string();
            }
            if let Some(n) = sv.get("network").and_then(|x| x.as_str()) {
                s.ss_network = n.to_string();
                s.tunnel_network = n.to_string();
            }
            if let Some(k) = sv.get("secretKey").and_then(|x| x.as_str()) {
                s.wg_secret_key = k.to_string();
            }
            if let Some(a) = sv.get("address").and_then(|x| x.as_str()) {
                s.tunnel_address = a.to_string();
            }
            if let Some(p) = sv.get("port").and_then(|x| x.as_i64()) {
                s.tunnel_port = p.to_string();
            }
            if let Some(name) = sv.get("name").and_then(|x| x.as_str()) {
                s.tun_name = name.to_string();
            }
        }

        if let Ok(st) = serde_json::from_str::<Value>(&v.stream_settings) {
            if let Some(net) = st.get("network").and_then(|x| x.as_str()) {
                s.network = if net == "tcp" { "raw".to_string() } else { net.to_string() };
            }
            if let Some(sec) = st.get("security").and_then(|x| x.as_str()) {
                s.security = sec.to_string();
            }
            if let Some(ws) = st.get("wsSettings") {
                s.ws_path = ws.get("path").and_then(|x| x.as_str()).unwrap_or("/").to_string();
                s.ws_host = ws.get("host").and_then(|x| x.as_str()).unwrap_or("").to_string();
            }
            if let Some(gr) = st.get("grpcSettings") {
                s.grpc_service = gr.get("serviceName").and_then(|x| x.as_str()).unwrap_or("").to_string();
            }
            if let Some(xh) = st.get("xhttpSettings") {
                s.xhttp_path = xh.get("path").and_then(|x| x.as_str()).unwrap_or("/").to_string();
                s.xhttp_host = xh.get("host").and_then(|x| x.as_str()).unwrap_or("").to_string();
                s.xhttp_mode = xh.get("mode").and_then(|x| x.as_str()).unwrap_or("auto").to_string();
            }
            if let Some(tls) = st.get("tlsSettings") {
                s.tls_server_name = tls.get("serverName").and_then(|x| x.as_str()).unwrap_or("").to_string();
                if let Some(certs) = tls.get("certificates").and_then(|x| x.as_array()).and_then(|a| a.first()) {
                    s.tls_cert_file = certs.get("certificateFile").and_then(|x| x.as_str()).unwrap_or("").to_string();
                    s.tls_key_file = certs.get("keyFile").and_then(|x| x.as_str()).unwrap_or("").to_string();
                }
            }
            if let Some(real) = st.get("realitySettings") {
                s.reality_dest = real
                    .get("target")
                    .or_else(|| real.get("dest"))
                    .and_then(|x| x.as_str())
                    .unwrap_or("")
                    .to_string();
                s.reality_private_key = real.get("privateKey").and_then(|x| x.as_str()).unwrap_or("").to_string();
                if let Some(sns) = real.get("serverNames").and_then(|x| x.as_array()) {
                    s.reality_server_names = sns.iter().filter_map(|x| x.as_str()).collect::<Vec<_>>().join(",");
                }
                if let Some(sids) = real.get("shortIds").and_then(|x| x.as_array()) {
                    s.reality_short_ids = sids.iter().filter_map(|x| x.as_str()).collect::<Vec<_>>().join(",");
                }
            }
        }

        if let Ok(sn) = serde_json::from_str::<Value>(&v.sniffing) {
            s.sniff_enabled = sn.get("enabled").and_then(|x| x.as_bool()).unwrap_or(true);
            if let Some(arr) = sn.get("destOverride").and_then(|x| x.as_array()) {
                s.sniff_dest_override = arr.iter().filter_map(|x| x.as_str()).collect::<Vec<_>>().join(",");
            }
        }
        s
    }

    fn build_payload(&self) -> Result<Value, String> {
        let port: i64 = self
            .port
            .trim()
            .parse()
            .map_err(|_| "端口号必须是有效整数".to_string())?;
        let total_gb: i64 = self.total_gb.trim().parse().unwrap_or(0);
        let total_bytes = total_gb.max(0) * 1024 * 1024 * 1024;

        let (settings_str, stream_str, sniffing_str) = if self.advanced_json_mode {
            // 校验 JSON 合法性
            serde_json::from_str::<Value>(&self.raw_settings)
                .map_err(|e| format!("settings JSON 格式错误: {e}"))?;
            serde_json::from_str::<Value>(&self.raw_stream)
                .map_err(|e| format!("streamSettings JSON 格式错误: {e}"))?;
            serde_json::from_str::<Value>(&self.raw_sniffing)
                .map_err(|e| format!("sniffing JSON 格式错误: {e}"))?;
            (
                self.raw_settings.clone(),
                self.raw_stream.clone(),
                self.raw_sniffing.clone(),
            )
        } else {
            let settings_val = match self.protocol.as_str() {
                "vless" => json!({
                    "clients": [],
                    "decryption": if self.decryption.trim().is_empty() { "none" } else { self.decryption.trim() },
                    "fallbacks": []
                }),
                "vmess" => json!({ "clients": [] }),
                "trojan" => json!({ "clients": [], "fallbacks": [] }),
                "shadowsocks" => json!({
                    "method": self.ss_method.trim(),
                    "password": self.ss_password.trim(),
                    "network": self.ss_network.trim(),
                    "clients": []
                }),
                "http" | "mixed" => {
                    let accounts = if !self.http_user.trim().is_empty() {
                        json!([{ "user": self.http_user.trim(), "pass": self.http_pass.trim() }])
                    } else {
                        json!([])
                    };
                    json!({ "accounts": accounts, "udp": true })
                }
                "wireguard" => json!({
                    "secretKey": self.wg_secret_key.trim(),
                    "mtu": self.wg_mtu.trim().parse::<i64>().unwrap_or(1420),
                    "peers": []
                }),
                "hysteria" => json!({
                    "version": 2,
                    "clients": []
                }),
                "tunnel" => json!({
                    "address": self.tunnel_address.trim(),
                    "port": self.tunnel_port.trim().parse::<i64>().unwrap_or(443),
                    "network": self.tunnel_network.trim()
                }),
                "tun" => json!({
                    "name": self.tun_name.trim(),
                    "MTU": self.tun_mtu.trim().parse::<i64>().unwrap_or(1500),
                    "userLevel": 0
                }),
                "masque" => json!({
                    "clients": []
                }),
                _ => json!({}),
            };

            let mut stream_val = json!({
                "network": self.network,
                "security": self.security,
            });

            match self.network.as_str() {
                "ws" => {
                    stream_val["wsSettings"] = json!({
                        "path": self.ws_path.trim(),
                        "host": self.ws_host.trim()
                    });
                }
                "grpc" => {
                    stream_val["grpcSettings"] = json!({
                        "serviceName": self.grpc_service.trim()
                    });
                }
                "httpupgrade" => {
                    stream_val["httpupgradeSettings"] = json!({
                        "path": self.ws_path.trim(),
                        "host": self.ws_host.trim()
                    });
                }
                "xhttp" => {
                    stream_val["xhttpSettings"] = json!({
                        "path": self.xhttp_path.trim(),
                        "host": self.xhttp_host.trim(),
                        "mode": self.xhttp_mode.trim()
                    });
                }
                _ => {}
            }

            if self.security == "tls" {
                let alpn: Vec<&str> = self
                    .tls_alpn
                    .split(',')
                    .map(|s| s.trim())
                    .filter(|s| !s.is_empty())
                    .collect();
                stream_val["tlsSettings"] = json!({
                    "serverName": self.tls_server_name.trim(),
                    "alpn": alpn,
                    "certificates": [{
                        "certificateFile": self.tls_cert_file.trim(),
                        "keyFile": self.tls_key_file.trim()
                    }]
                });
            } else if self.security == "reality" {
                let sns: Vec<&str> = self
                    .reality_server_names
                    .split(',')
                    .map(|s| s.trim())
                    .filter(|s| !s.is_empty())
                    .collect();
                let sids: Vec<&str> = self
                    .reality_short_ids
                    .split(',')
                    .map(|s| s.trim())
                    .filter(|s| !s.is_empty())
                    .collect();
                stream_val["realitySettings"] = json!({
                    "show": false,
                    "target": self.reality_dest.trim(),
                    "serverNames": sns,
                    "privateKey": self.reality_private_key.trim(),
                    "shortIds": sids,
                    "settings": {
                        "publicKey": self.reality_public_key.trim(),
                        "fingerprint": "chrome"
                    }
                });
            }

            if self.sockopt_tfo || self.sockopt_tproxy != "off" {
                stream_val["sockopt"] = json!({
                    "tcpFastOpen": self.sockopt_tfo,
                    "tproxy": self.sockopt_tproxy
                });
            }

            let overrides: Vec<&str> = self
                .sniff_dest_override
                .split(',')
                .map(|s| s.trim())
                .filter(|s| !s.is_empty())
                .collect();
            let sniff_val = json!({
                "enabled": self.sniff_enabled,
                "destOverride": overrides
            });

            (
                serde_json::to_string(&settings_val).unwrap_or_else(|_| "{}".to_string()),
                serde_json::to_string(&stream_val).unwrap_or_else(|_| "{}".to_string()),
                serde_json::to_string(&sniff_val).unwrap_or_else(|_| "{}".to_string()),
            )
        };

        Ok(json!({
            "remark": self.remark.trim(),
            "protocol": self.protocol,
            "listen": self.listen.trim(),
            "port": port,
            "enable": self.enable,
            "total": total_bytes,
            "trafficReset": self.traffic_reset,
            "shareAddrStrategy": self.share_addr_strategy,
            "shareAddr": self.share_addr.trim(),
            "settings": settings_str,
            "streamSettings": stream_str,
            "sniffing": sniffing_str,
        }))
    }
}

#[component]
pub fn InboundsPage(mut ctx: AppCtx) -> Element {
    let mut items = use_signal(Vec::<InboundView>::new);
    let mut loading = use_signal(|| false);
    let mut search = use_signal(String::new);
    let mut selected_ids = use_signal(Vec::<i64>::new);

    // 表单弹窗
    let mut show_form = use_signal(|| false);
    let mut form = use_signal(InboundFormState::new_default);
    let mut saving = use_signal(|| false);

    // 导入弹窗
    let mut show_import = use_signal(|| false);
    let mut import_json = use_signal(String::new);

    // Fallbacks 弹窗
    let mut fb_inbound_id = use_signal(|| Option::<i64>::None);
    let mut fb_entries = use_signal(Vec::<FallbackEntry>::new);

    let mut load_list = move || {
        let Some(api) = ctx.api() else { return };
        loading.set(true);
        spawn(async move {
            match api.inbounds_list().await {
                Ok(list) => items.set(list),
                Err(e) => ctx.toast_err(format!("加载入站失败: {e}")),
            }
            loading.set(false);
        });
    };

    use_effect(move || {
        load_list();
    });

    let query = search().to_lowercase();
    let filtered: Vec<InboundView> = items()
        .into_iter()
        .filter(|it| {
            query.is_empty()
                || it.remark.to_lowercase().contains(&query)
                || it.protocol.to_lowercase().contains(&query)
                || it.tag.to_lowercase().contains(&query)
                || it.port.to_string().contains(&query)
        })
        .collect();

    let speeds = (ctx.inbound_speeds)();

    rsx! {
        // 顶部操作栏
        div { class: "card",
            div { class: "row",
                input {
                    class: "input",
                    style: "flex: 1;",
                    placeholder: "搜索备注 / 协议 / 端口 / Tag...",
                    value: "{search}",
                    oninput: move |e| search.set(e.value())
                }
                button {
                    class: "btn btn-primary",
                    onclick: move |_| {
                        form.set(InboundFormState::new_default());
                        show_form.set(true);
                    },
                    "+ 新建"
                }
            }
            div { class: "row",
                button { class: "btn btn-sm", onclick: move |_| load_list(), "刷新" }
                button { class: "btn btn-sm", onclick: move |_| show_import.set(true), "导入 JSON" }
                button {
                    class: "btn btn-sm",
                    onclick: move |_| {
                        let Some(api) = ctx.api() else { return };
                        spawn(async move {
                            match api.inbounds_all_links().await {
                                Ok(links) => {
                                    if links.is_empty() {
                                        ctx.toast_err("暂无可分享的入站链接");
                                    } else {
                                        ctx.show_qr("全部入站分享链接", links.join("\n"));
                                    }
                                }
                                Err(e) => ctx.toast_err(format!("获取链接失败: {e}")),
                            }
                        });
                    },
                    "全部链接"
                }
                button {
                    class: "btn btn-sm",
                    onclick: move |_| {
                        let Some(api) = ctx.api() else { return };
                        spawn(async move {
                            match api.inbounds_reset_all_traffic().await {
                                Ok(_) => {
                                    ctx.toast_ok("已重置全部入站流量");
                                    load_list();
                                }
                                Err(e) => ctx.toast_err(format!("重置失败: {e}")),
                            }
                        });
                    },
                    "重置全流量"
                }
                if !selected_ids().is_empty() {
                    button {
                        class: "btn btn-danger btn-sm",
                        onclick: move |_| {
                            let Some(api) = ctx.api() else { return };
                            let ids = selected_ids();
                            spawn(async move {
                                match api.inbounds_bulk_del(&ids).await {
                                    Ok(_) => {
                                        ctx.toast_ok(format!("已批量删除 {} 个入站", ids.len()));
                                        selected_ids.set(vec![]);
                                        load_list();
                                    }
                                    Err(e) => ctx.toast_err(format!("批量删除失败: {e}")),
                                }
                            });
                        },
                        "批量删除 ({selected_ids().len()})"
                    }
                }
            }
        }

        if loading() && filtered.is_empty() {
            div { class: "card muted", "正在加载入站列表..." }
        } else if filtered.is_empty() {
            div { class: "card muted", "暂无入站配置，点击右上角「+ 新建」创建。" }
        }

        for item in filtered {
            {
                let id = item.id;
                let enabled = item.enable;
                let sp = speeds.get(&item.tag).cloned().unwrap_or_default();
                let is_sel = selected_ids().contains(&id);
                let item_for_edit = item.clone();
                let remark_label = if item.remark.is_empty() { item.tag.clone() } else { item.remark.clone() };
                rsx! {
                    div { key: "{id}", class: "card",
                        div { class: "card-header",
                            div { class: "row",
                                input {
                                    r#type: "checkbox",
                                    checked: is_sel,
                                    onchange: move |e| {
                                        let mut vec = selected_ids.write();
                                        if e.checked() {
                                            if !vec.contains(&id) { vec.push(id); }
                                        } else {
                                            vec.retain(|x| *x != id);
                                        }
                                    }
                                }
                                div {
                                    div { class: "card-title", "{remark_label}" }
                                    div { class: "muted mono", "{item.protocol.to_uppercase()} :{item.port}  |  {item.tag}" }
                                }
                            }
                            span {
                                class: if enabled { "badge badge-ok" } else { "badge badge-err" },
                                if enabled { "已启用" } else { "已禁用" }
                            }
                        }

                        div { class: "grid-2",
                            div { class: "stat-box",
                                div { class: "stat-label", "累计流量 (上 / 下)" }
                                div { class: "mono", "↑ {format_bytes(item.up)}" }
                                div { class: "mono", "↓ {format_bytes(item.down)}" }
                            }
                            div { class: "stat-box",
                                div { class: "stat-label", "实时速率 & 客户端数" }
                                div { class: "mono", "↑ {format_speed(sp.up)} / ↓ {format_speed(sp.down)}" }
                                div { class: "muted", "客户端: {item.client_stats.len()}" }
                            }
                        }

                        div { class: "row",
                            button {
                                class: "btn btn-sm",
                                onclick: move |_| {
                                    let Some(api) = ctx.api() else { return };
                                    spawn(async move {
                                        match api.inbound_set_enable(id, !enabled).await {
                                            Ok(_) => {
                                                ctx.toast_ok(if !enabled { "已启用入站" } else { "已禁用入站" });
                                                load_list();
                                            }
                                            Err(e) => ctx.toast_err(format!("切换失败: {e}")),
                                        }
                                    });
                                },
                                if enabled { "禁用" } else { "启用" }
                            }
                            button {
                                class: "btn btn-sm",
                                onclick: move |_| {
                                    form.set(InboundFormState::from_view(&item_for_edit));
                                    show_form.set(true);
                                },
                                "编辑"
                            }
                            button {
                                class: "btn btn-sm",
                                onclick: move |_| {
                                    let Some(api) = ctx.api() else { return };
                                    let title = format!("分享二维码 - {remark_label}");
                                    spawn(async move {
                                        match api.inbound_links(id).await {
                                            Ok(links) => {
                                                if let Some(first) = links.first() {
                                                    ctx.show_qr(title, first.clone());
                                                } else {
                                                    ctx.toast_err("该入站暂无可用分享链接");
                                                }
                                            }
                                            Err(e) => ctx.toast_err(format!("获取链接失败: {e}")),
                                        }
                                    });
                                },
                                "二维码"
                            }
                            if item.protocol == "vless" || item.protocol == "trojan" {
                                button {
                                    class: "btn btn-sm",
                                    onclick: move |_| {
                                        let Some(api) = ctx.api() else { return };
                                        fb_inbound_id.set(Some(id));
                                        spawn(async move {
                                            match api.inbound_fallbacks_get(id).await {
                                                Ok(list) => fb_entries.set(list),
                                                Err(e) => ctx.toast_err(format!("读取 Fallbacks 失败: {e}")),
                                            }
                                        });
                                    },
                                    "Fallbacks"
                                }
                            }
                            button {
                                class: "btn btn-sm",
                                onclick: move |_| {
                                    let Some(api) = ctx.api() else { return };
                                    spawn(async move {
                                        match api.inbound_reset_traffic(id).await {
                                            Ok(_) => {
                                                ctx.toast_ok("已重置该入站流量");
                                                load_list();
                                            }
                                            Err(e) => ctx.toast_err(format!("重置失败: {e}")),
                                        }
                                    });
                                },
                                "重置流量"
                            }
                            button {
                                class: "btn btn-danger btn-sm",
                                onclick: move |_| {
                                    let Some(api) = ctx.api() else { return };
                                    spawn(async move {
                                        match api.inbound_delete(id).await {
                                            Ok(_) => {
                                                ctx.toast_ok("已删除入站");
                                                load_list();
                                            }
                                            Err(e) => ctx.toast_err(format!("删除失败: {e}")),
                                        }
                                    });
                                },
                                "删除"
                            }
                        }
                    }
                }
            }
        }

        // 新建 / 编辑入站表单 Sheet（覆盖全部 11 种协议 + 传输 + TLS/REALITY + Sniffing/Sockopt）
        if show_form() {
            div {
                class: "modal-backdrop",
                onclick: move |_| show_form.set(false),
                div {
                    class: "modal-sheet",
                    onclick: move |e| e.stop_propagation(),
                    div { class: "row-between",
                        div { class: "card-title",
                            if form().editing_id.is_some() { "编辑入站配置" } else { "新建入站配置" }
                        }
                        button { class: "btn btn-sm", onclick: move |_| show_form.set(false), "关闭" }
                    }

                    div { class: "grid-2",
                        div { class: "field",
                            label { class: "field-label", "备注" }
                            input {
                                class: "input",
                                value: "{form().remark}",
                                oninput: move |e| form.write().remark = e.value()
                            }
                        }
                        div { class: "field",
                            label { class: "field-label", "协议 (11种)" }
                            select {
                                class: "select",
                                value: "{form().protocol}",
                                onchange: move |e| form.write().protocol = e.value(),
                                for p in INBOUND_PROTOCOLS {
                                    option { value: "{p}", "{p.to_uppercase()}" }
                                }
                            }
                        }
                    }

                    div { class: "grid-2",
                        div { class: "field",
                            label { class: "field-label", "监听地址 (空=0.0.0.0)" }
                            input {
                                class: "input",
                                value: "{form().listen}",
                                oninput: move |e| form.write().listen = e.value()
                            }
                        }
                        div { class: "field",
                            label { class: "field-label", "监听端口" }
                            input {
                                class: "input",
                                r#type: "number",
                                value: "{form().port}",
                                oninput: move |e| form.write().port = e.value()
                            }
                        }
                    }

                    div { class: "grid-2",
                        div { class: "field",
                            label { class: "field-label", "流量上限 (GB, 0=不限)" }
                            input {
                                class: "input",
                                r#type: "number",
                                value: "{form().total_gb}",
                                oninput: move |e| form.write().total_gb = e.value()
                            }
                        }
                        div { class: "field",
                            label { class: "field-label", "流量重置周期" }
                            select {
                                class: "select",
                                value: "{form().traffic_reset}",
                                onchange: move |e| form.write().traffic_reset = e.value(),
                                option { value: "never", "不重置" }
                                option { value: "hourly", "每小时" }
                                option { value: "daily", "每天" }
                                option { value: "weekly", "每周" }
                                option { value: "monthly", "每月" }
                            }
                        }
                    }

                    div { class: "grid-2",
                        div { class: "field",
                            label { class: "field-label", "分享地址策略" }
                            select {
                                class: "select",
                                value: "{form().share_addr_strategy}",
                                onchange: move |e| form.write().share_addr_strategy = e.value(),
                                option { value: "node", "使用节点地址" }
                                option { value: "listen", "使用监听地址" }
                                option { value: "custom", "自定义地址" }
                            }
                        }
                        if form().share_addr_strategy == "custom" {
                            div { class: "field",
                                label { class: "field-label", "自定义分享地址" }
                                input {
                                    class: "input",
                                    value: "{form().share_addr}",
                                    oninput: move |e| form.write().share_addr = e.value()
                                }
                            }
                        }
                    }

                    label { class: "switch-row",
                        span { "高级 JSON 原始编辑模式" }
                        input {
                            r#type: "checkbox",
                            checked: form().advanced_json_mode,
                            onchange: move |e| form.write().advanced_json_mode = e.checked()
                        }
                    }

                    if form().advanced_json_mode {
                        div { class: "field",
                            label { class: "field-label", "settings JSON" }
                            textarea {
                                class: "textarea",
                                value: "{form().raw_settings}",
                                oninput: move |e| form.write().raw_settings = e.value()
                            }
                        }
                        div { class: "field",
                            label { class: "field-label", "streamSettings JSON" }
                            textarea {
                                class: "textarea",
                                value: "{form().raw_stream}",
                                oninput: move |e| form.write().raw_stream = e.value()
                            }
                        }
                        div { class: "field",
                            label { class: "field-label", "sniffing JSON" }
                            textarea {
                                class: "textarea",
                                value: "{form().raw_sniffing}",
                                oninput: move |e| form.write().raw_sniffing = e.value()
                            }
                        }
                    } else {
                        // 协议专属字段区
                        if form().protocol == "vless" {
                            div { class: "field",
                                label { class: "field-label", "VLESS Decryption" }
                                input {
                                    class: "input",
                                    value: "{form().decryption}",
                                    oninput: move |e| form.write().decryption = e.value()
                                }
                            }
                        } else if form().protocol == "shadowsocks" {
                            div { class: "grid-2",
                                div { class: "field",
                                    label { class: "field-label", "加密方式" }
                                    input {
                                        class: "input",
                                        value: "{form().ss_method}",
                                        oninput: move |e| form.write().ss_method = e.value()
                                    }
                                }
                                div { class: "field",
                                    label { class: "field-label", "密码 / 密钥" }
                                    input {
                                        class: "input",
                                        value: "{form().ss_password}",
                                        oninput: move |e| form.write().ss_password = e.value()
                                    }
                                }
                            }
                        } else if form().protocol == "http" || form().protocol == "mixed" {
                            div { class: "grid-2",
                                div { class: "field",
                                    label { class: "field-label", "认证用户名 (可选)" }
                                    input {
                                        class: "input",
                                        value: "{form().http_user}",
                                        oninput: move |e| form.write().http_user = e.value()
                                    }
                                }
                                div { class: "field",
                                    label { class: "field-label", "认证密码 (可选)" }
                                    input {
                                        class: "input",
                                        value: "{form().http_pass}",
                                        oninput: move |e| form.write().http_pass = e.value()
                                    }
                                }
                            }
                        } else if form().protocol == "wireguard" {
                            div { class: "grid-2",
                                div { class: "field",
                                    label { class: "field-label", "Secret Key" }
                                    input {
                                        class: "input",
                                        value: "{form().wg_secret_key}",
                                        oninput: move |e| form.write().wg_secret_key = e.value()
                                    }
                                }
                                div { class: "field",
                                    label { class: "field-label", "MTU" }
                                    input {
                                        class: "input",
                                        value: "{form().wg_mtu}",
                                        oninput: move |e| form.write().wg_mtu = e.value()
                                    }
                                }
                            }
                        } else if form().protocol == "tunnel" {
                            div { class: "grid-2",
                                div { class: "field",
                                    label { class: "field-label", "转发目标地址" }
                                    input {
                                        class: "input",
                                        value: "{form().tunnel_address}",
                                        oninput: move |e| form.write().tunnel_address = e.value()
                                    }
                                }
                                div { class: "field",
                                    label { class: "field-label", "转发目标端口" }
                                    input {
                                        class: "input",
                                        value: "{form().tunnel_port}",
                                        oninput: move |e| form.write().tunnel_port = e.value()
                                    }
                                }
                            }
                        } else if form().protocol == "tun" {
                            div { class: "grid-2",
                                div { class: "field",
                                    label { class: "field-label", "TUN 网卡名" }
                                    input {
                                        class: "input",
                                        value: "{form().tun_name}",
                                        oninput: move |e| form.write().tun_name = e.value()
                                    }
                                }
                                div { class: "field",
                                    label { class: "field-label", "MTU" }
                                    input {
                                        class: "input",
                                        value: "{form().tun_mtu}",
                                        oninput: move |e| form.write().tun_mtu = e.value()
                                    }
                                }
                            }
                        }

                        div { class: "divider" }
                        div { class: "grid-2",
                            div { class: "field",
                                label { class: "field-label", "传输协议" }
                                select {
                                    class: "select",
                                    value: "{form().network}",
                                    onchange: move |e| form.write().network = e.value(),
                                    for n in NETWORKS {
                                        option { value: "{n}", "{n.to_uppercase()}" }
                                    }
                                }
                            }
                            div { class: "field",
                                label { class: "field-label", "传输安全" }
                                select {
                                    class: "select",
                                    value: "{form().security}",
                                    onchange: move |e| form.write().security = e.value(),
                                    option { value: "none", "无 (None)" }
                                    option { value: "tls", "TLS" }
                                    option { value: "reality", "REALITY" }
                                }
                            }
                        }

                        if form().network == "ws" || form().network == "httpupgrade" {
                            div { class: "grid-2",
                                div { class: "field",
                                    label { class: "field-label", "Path" }
                                    input {
                                        class: "input",
                                        value: "{form().ws_path}",
                                        oninput: move |e| form.write().ws_path = e.value()
                                    }
                                }
                                div { class: "field",
                                    label { class: "field-label", "Host" }
                                    input {
                                        class: "input",
                                        value: "{form().ws_host}",
                                        oninput: move |e| form.write().ws_host = e.value()
                                    }
                                }
                            }
                        } else if form().network == "grpc" {
                            div { class: "field",
                                label { class: "field-label", "gRPC ServiceName" }
                                input {
                                    class: "input",
                                    value: "{form().grpc_service}",
                                    oninput: move |e| form.write().grpc_service = e.value()
                                }
                            }
                        } else if form().network == "xhttp" {
                            div { class: "grid-3",
                                div { class: "field",
                                    label { class: "field-label", "Path" }
                                    input {
                                        class: "input",
                                        value: "{form().xhttp_path}",
                                        oninput: move |e| form.write().xhttp_path = e.value()
                                    }
                                }
                                div { class: "field",
                                    label { class: "field-label", "Host" }
                                    input {
                                        class: "input",
                                        value: "{form().xhttp_host}",
                                        oninput: move |e| form.write().xhttp_host = e.value()
                                    }
                                }
                                div { class: "field",
                                    label { class: "field-label", "Mode" }
                                    input {
                                        class: "input",
                                        value: "{form().xhttp_mode}",
                                        oninput: move |e| form.write().xhttp_mode = e.value()
                                    }
                                }
                            }
                        }

                        if form().security == "tls" {
                            div { class: "field",
                                label { class: "field-label", "Server Name (SNI)" }
                                input {
                                    class: "input",
                                    value: "{form().tls_server_name}",
                                    oninput: move |e| form.write().tls_server_name = e.value()
                                }
                            }
                            div { class: "grid-2",
                                div { class: "field",
                                    label { class: "field-label", "公钥证书路径" }
                                    input {
                                        class: "input",
                                        value: "{form().tls_cert_file}",
                                        oninput: move |e| form.write().tls_cert_file = e.value()
                                    }
                                }
                                div { class: "field",
                                    label { class: "field-label", "私钥文件路径" }
                                    input {
                                        class: "input",
                                        value: "{form().tls_key_file}",
                                        oninput: move |e| form.write().tls_key_file = e.value()
                                    }
                                }
                            }
                        } else if form().security == "reality" {
                            div { class: "grid-2",
                                div { class: "field",
                                    label { class: "field-label", "Target (Dest)" }
                                    input {
                                        class: "input",
                                        value: "{form().reality_dest}",
                                        oninput: move |e| form.write().reality_dest = e.value()
                                    }
                                }
                                div { class: "field",
                                    label { class: "field-label", "ServerNames (逗号分隔)" }
                                    input {
                                        class: "input",
                                        value: "{form().reality_server_names}",
                                        oninput: move |e| form.write().reality_server_names = e.value()
                                    }
                                }
                            }
                            div { class: "field",
                                div { class: "row-between",
                                    label { class: "field-label", "REALITY Private / Public Key" }
                                    button {
                                        class: "btn btn-sm",
                                        onclick: move |_| {
                                            let Some(api) = ctx.api() else { return };
                                            spawn(async move {
                                                match api.gen_x25519().await {
                                                    Ok(pair) => {
                                                        form.write().reality_private_key = pair.private_key;
                                                        form.write().reality_public_key = pair.public_key;
                                                        ctx.toast_ok("已生成 x25519 密钥对");
                                                    }
                                                    Err(e) => ctx.toast_err(format!("生成失败: {e}")),
                                                }
                                            });
                                        },
                                        "一键生成 x25519"
                                    }
                                }
                                input {
                                    class: "input mono",
                                    placeholder: "PrivateKey",
                                    value: "{form().reality_private_key}",
                                    oninput: move |e| form.write().reality_private_key = e.value()
                                }
                                input {
                                    class: "input mono",
                                    placeholder: "PublicKey",
                                    value: "{form().reality_public_key}",
                                    oninput: move |e| form.write().reality_public_key = e.value()
                                }
                            }
                            div { class: "field",
                                label { class: "field-label", "ShortIds (逗号分隔)" }
                                input {
                                    class: "input mono",
                                    value: "{form().reality_short_ids}",
                                    oninput: move |e| form.write().reality_short_ids = e.value()
                                }
                            }
                        }

                        div { class: "divider" }
                        label { class: "switch-row",
                            span { "开启流量嗅探 (Sniffing)" }
                            input {
                                r#type: "checkbox",
                                checked: form().sniff_enabled,
                                onchange: move |e| form.write().sniff_enabled = e.checked()
                            }
                        }
                        if form().sniff_enabled {
                            div { class: "field",
                                label { class: "field-label", "嗅探目标 (destOverride)" }
                                input {
                                    class: "input",
                                    value: "{form().sniff_dest_override}",
                                    oninput: move |e| form.write().sniff_dest_override = e.value()
                                }
                            }
                        }
                        label { class: "switch-row",
                            span { "Sockopt: TCP Fast Open" }
                            input {
                                r#type: "checkbox",
                                checked: form().sockopt_tfo,
                                onchange: move |e| form.write().sockopt_tfo = e.checked()
                            }
                        }
                    }

                    button {
                        class: "btn btn-primary btn-block",
                        disabled: saving(),
                        onclick: move |_| {
                            let Some(api) = ctx.api() else { return };
                            let f = form();
                            match f.build_payload() {
                                Ok(payload) => {
                                    saving.set(true);
                                    spawn(async move {
                                        let res = match f.editing_id {
                                            Some(id) => api.inbound_update(id, payload).await,
                                            None => api.inbound_add(payload).await,
                                        };
                                        match res {
                                            Ok(_) => {
                                                ctx.toast_ok("入站配置已保存并应用");
                                                show_form.set(false);
                                                load_list();
                                            }
                                            Err(e) => ctx.toast_err(format!("保存失败: {e}")),
                                        }
                                        saving.set(false);
                                    });
                                }
                                Err(msg) => ctx.toast_err(msg),
                            }
                        },
                        if saving() { "校验并应用中..." } else { "保存并应用配置" }
                    }
                }
            }
        }

        // 导入入站弹窗
        if show_import() {
            div {
                class: "modal-backdrop",
                onclick: move |_| show_import.set(false),
                div {
                    class: "modal-sheet",
                    onclick: move |e| e.stop_propagation(),
                    div { class: "row-between",
                        div { class: "card-title", "导入入站 JSON" }
                        button { class: "btn btn-sm", onclick: move |_| show_import.set(false), "关闭" }
                    }
                    textarea {
                        class: "textarea",
                        style: "min-height: 180px;",
                        placeholder: "粘贴单个入站 JSON 配置...",
                        value: "{import_json}",
                        oninput: move |e| import_json.set(e.value())
                    }
                    button {
                        class: "btn btn-primary btn-block",
                        onclick: move |_| {
                            let Some(api) = ctx.api() else { return };
                            let raw = import_json();
                            spawn(async move {
                                match api.inbound_import(&raw).await {
                                    Ok(_) => {
                                        ctx.toast_ok("入站导入成功");
                                        show_import.set(false);
                                        import_json.set(String::new());
                                        load_list();
                                    }
                                    Err(e) => ctx.toast_err(format!("导入失败: {e}")),
                                }
                            });
                        },
                        "确认导入"
                    }
                }
            }
        }

        // Fallbacks 管理弹窗
        if let Some(inb_id) = fb_inbound_id() {
            div {
                class: "modal-backdrop",
                onclick: move |_| fb_inbound_id.set(None),
                div {
                    class: "modal-sheet",
                    onclick: move |e| e.stop_propagation(),
                    div { class: "row-between",
                        div { class: "card-title", "Fallbacks 管理 (#{inb_id})" }
                        button { class: "btn btn-sm", onclick: move |_| fb_inbound_id.set(None), "关闭" }
                    }
                    for (idx, fb) in fb_entries().into_iter().enumerate() {
                        div { key: "{idx}", class: "stat-box",
                            div { class: "grid-2",
                                input {
                                    class: "input",
                                    placeholder: "dest (如 80 或 /run/xx.sock)",
                                    value: "{fb.dest}",
                                    oninput: move |e| fb_entries.write()[idx].dest = e.value()
                                }
                                input {
                                    class: "input",
                                    placeholder: "path (可选)",
                                    value: "{fb.path}",
                                    oninput: move |e| fb_entries.write()[idx].path = e.value()
                                }
                            }
                            div { class: "grid-2",
                                input {
                                    class: "input",
                                    placeholder: "alpn (如 h2)",
                                    value: "{fb.alpn}",
                                    oninput: move |e| fb_entries.write()[idx].alpn = e.value()
                                }
                                button {
                                    class: "btn btn-danger btn-sm",
                                    onclick: move |_| {
                                        fb_entries.write().remove(idx);
                                    },
                                    "移除此项"
                                }
                            }
                        }
                    }
                    div { class: "row",
                        button {
                            class: "btn btn-sm",
                            onclick: move |_| fb_entries.write().push(FallbackEntry::default()),
                            "+ 添加 Fallback"
                        }
                        button {
                            class: "btn btn-primary btn-sm",
                            onclick: move |_| {
                                let Some(api) = ctx.api() else { return };
                                let list = fb_entries();
                                spawn(async move {
                                    match api.inbound_fallbacks_put(inb_id, &list).await {
                                        Ok(_) => {
                                            ctx.toast_ok("Fallbacks 已保存");
                                            fb_inbound_id.set(None);
                                        }
                                        Err(e) => ctx.toast_err(format!("保存失败: {e}")),
                                    }
                                });
                            },
                            "保存 Fallbacks"
                        }
                    }
                }
            }
        }
    }
}
