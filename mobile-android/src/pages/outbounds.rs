use std::collections::HashMap;

use dioxus::prelude::*;
use serde_json::{json, Value};

use crate::api::types::{
    OutboundCheckStatus, OutboundSubView, OutboundTestResult, OutboundTrafficItem, XrayConfigBundle,
};
use crate::state::AppCtx;
use crate::utils::{format_bytes, format_timestamp_cn};

const OUTBOUND_PROTOCOLS: &[&str] = &[
    "freedom",
    "blackhole",
    "vless",
    "vmess",
    "trojan",
    "shadowsocks",
    "socks",
    "http",
    "wireguard",
    "hysteria",
    "dns",
    "loopback",
    "masque",
];

#[derive(Debug, Clone, Default)]
struct OutboundForm {
    edit_index: Option<usize>,
    tag: String,
    protocol: String,
    address: String,
    port: String,
    uuid_or_pass: String,
    flow: String,
    method: String,
    network: String,
    security: String,
    sni: String,
    public_key: String,
    short_id: String,
    raw_json_mode: bool,
    raw_json: String,
}

impl OutboundForm {
    fn new_default() -> Self {
        Self {
            protocol: "vless".to_string(),
            port: "443".to_string(),
            method: "2022-blake3-aes-128-gcm".to_string(),
            network: "raw".to_string(),
            security: "tls".to_string(),
            raw_json: "{}".to_string(),
            ..Default::default()
        }
    }

    fn from_value(idx: usize, v: &Value) -> Self {
        let mut f = Self::new_default();
        f.edit_index = Some(idx);
        f.tag = v.get("tag").and_then(|x| x.as_str()).unwrap_or("").to_string();
        f.protocol = v
            .get("protocol")
            .and_then(|x| x.as_str())
            .unwrap_or("freedom")
            .to_string();
        f.raw_json = serde_json::to_string_pretty(v).unwrap_or_else(|_| "{}".to_string());
        if let Some(st) = v.get("streamSettings") {
            f.network = st
                .get("network")
                .and_then(|x| x.as_str())
                .unwrap_or("raw")
                .to_string();
            f.security = st
                .get("security")
                .and_then(|x| x.as_str())
                .unwrap_or("none")
                .to_string();
        }
        f
    }

    fn to_value(&self) -> Result<Value, String> {
        if self.raw_json_mode {
            return serde_json::from_str::<Value>(&self.raw_json)
                .map_err(|e| format!("出站 JSON 格式错误: {e}"));
        }
        if self.tag.trim().is_empty() {
            return Err("请填写出站 Tag".to_string());
        }
        let port: i64 = self.port.trim().parse().unwrap_or(443);
        let settings = match self.protocol.as_str() {
            "freedom" => json!({ "domainStrategy": "AsIs" }),
            "blackhole" => json!({ "response": { "type": "none" } }),
            "vless" => json!({
                "vnext": [{
                    "address": self.address.trim(),
                    "port": port,
                    "users": [{
                        "id": self.uuid_or_pass.trim(),
                        "encryption": "none",
                        "flow": self.flow.trim()
                    }]
                }]
            }),
            "vmess" => json!({
                "vnext": [{
                    "address": self.address.trim(),
                    "port": port,
                    "users": [{
                        "id": self.uuid_or_pass.trim(),
                        "security": "auto"
                    }]
                }]
            }),
            "trojan" => json!({
                "servers": [{
                    "address": self.address.trim(),
                    "port": port,
                    "password": self.uuid_or_pass.trim()
                }]
            }),
            "shadowsocks" => json!({
                "servers": [{
                    "address": self.address.trim(),
                    "port": port,
                    "method": self.method.trim(),
                    "password": self.uuid_or_pass.trim()
                }]
            }),
            "socks" | "http" => json!({
                "servers": [{
                    "address": self.address.trim(),
                    "port": port
                }]
            }),
            "wireguard" => json!({
                "secretKey": self.uuid_or_pass.trim(),
                "address": ["10.0.0.2/32"],
                "peers": [{
                    "endpoint": format!("{}:{}", self.address.trim(), port),
                    "publicKey": self.public_key.trim()
                }]
            }),
            "hysteria" => json!({
                "version": 2,
                "address": self.address.trim(),
                "port": port,
                "auth": self.uuid_or_pass.trim()
            }),
            "dns" => json!({}),
            "loopback" => json!({ "inboundTag": self.address.trim() }),
            "masque" => json!({ "endpoint": format!("{}:{}", self.address.trim(), port) }),
            _ => json!({}),
        };

        let mut obj = json!({
            "tag": self.tag.trim(),
            "protocol": self.protocol,
            "settings": settings,
        });

        if matches!(
            self.protocol.as_str(),
            "vless" | "vmess" | "trojan" | "shadowsocks" | "hysteria"
        ) {
            let mut stream = json!({
                "network": self.network,
                "security": self.security,
            });
            if self.security == "tls" {
                stream["tlsSettings"] = json!({ "serverName": self.sni.trim() });
            } else if self.security == "reality" {
                stream["realitySettings"] = json!({
                    "serverName": self.sni.trim(),
                    "publicKey": self.public_key.trim(),
                    "shortId": self.short_id.trim(),
                    "fingerprint": "chrome"
                });
            }
            obj["streamSettings"] = stream;
        }
        Ok(obj)
    }
}

#[component]
pub fn OutboundsPage(mut ctx: AppCtx) -> Element {
    let mut sub_tab = use_signal(|| "list".to_string()); // list | subs | check
    let mut bundle = use_signal(XrayConfigBundle::default);
    let mut traffic_map = use_signal(HashMap::<String, OutboundTrafficItem>::new);
    let mut subs = use_signal(Vec::<OutboundSubView>::new);
    let mut check_status = use_signal(OutboundCheckStatus::default);
    let mut test_results = use_signal(HashMap::<String, OutboundTestResult>::new);
    let mut testing = use_signal(|| false);

    // 出站表单
    let mut show_form = use_signal(|| false);
    let mut form = use_signal(OutboundForm::new_default);

    // 订阅表单
    let mut show_sub_form = use_signal(|| false);
    let mut sub_remark = use_signal(String::new);
    let mut sub_url = use_signal(String::new);
    let mut sub_prefix = use_signal(String::new);
    let mut sub_proxy = use_signal(String::new);
    let mut sub_interval = use_signal(|| "600".to_string());

    let load_all = move || {
        let Some(api) = ctx.api() else { return };
        spawn(async move {
            match api.xray_config_bundle().await {
                Ok(b) => bundle.set(b),
                Err(e) => ctx.toast_err(format!("加载出站配置失败: {e}")),
            }
            if let Ok(tr) = api.outbounds_traffic(None).await {
                let map = tr.into_iter().map(|i| (i.tag.clone(), i)).collect();
                traffic_map.set(map);
            }
            if let Ok(s) = api.outbound_subs_list().await {
                subs.set(s);
            }
            if let Ok(cs) = api.outbound_check_status().await {
                check_status.set(cs);
            }
        });
    };

    use_effect(move || {
        load_all();
    });

    let cur_bundle = bundle();
    let outbounds_vec: Vec<Value> = cur_bundle
        .xray_setting
        .get("outbounds")
        .and_then(|x| x.as_array())
        .cloned()
        .unwrap_or_default();

    let tr_map = traffic_map();
    let t_res = test_results();

    rsx! {
        div { class: "seg-tabs",
            button {
                class: if sub_tab() == "list" { "seg-tab active" } else { "seg-tab" },
                onclick: move |_| sub_tab.set("list".to_string()),
                "出站列表 ({outbounds_vec.len()})"
            }
            button {
                class: if sub_tab() == "subs" { "seg-tab active" } else { "seg-tab" },
                onclick: move |_| sub_tab.set("subs".to_string()),
                "出站订阅 ({subs().len()})"
            }
            button {
                class: if sub_tab() == "check" { "seg-tab active" } else { "seg-tab" },
                onclick: move |_| sub_tab.set("check".to_string()),
                "定时检测状态"
            }
        }

        if sub_tab() == "list" {
            div { class: "card",
                div { class: "row",
                    button {
                        class: "btn btn-primary btn-sm",
                        onclick: move |_| {
                            form.set(OutboundForm::new_default());
                            show_form.set(true);
                        },
                        "+ 新建出站"
                    }
                    button {
                        class: "btn btn-sm",
                        disabled: testing(),
                        onclick: move |_| {
                            let Some(api) = ctx.api() else { return };
                            let arr = bundle()
                                .xray_setting
                                .get("outbounds")
                                .cloned()
                                .unwrap_or_else(|| Value::Array(vec![]));
                            testing.set(true);
                            spawn(async move {
                                match api.test_outbounds(&arr, "real").await {
                                    Ok(res) => {
                                        let map = res.into_iter().map(|r| (r.tag.clone(), r)).collect();
                                        test_results.set(map);
                                        ctx.toast_ok("出站真实连接检测完成");
                                    }
                                    Err(e) => ctx.toast_err(format!("测速失败: {e}")),
                                }
                                testing.set(false);
                            });
                        },
                        if testing() { "检测中..." } else { "一键真实测速" }
                    }
                    button {
                        class: "btn btn-sm",
                        onclick: move |_| {
                            let Some(api) = ctx.api() else { return };
                            spawn(async move {
                                match api.reset_outbound_traffic(None).await {
                                    Ok(_) => {
                                        ctx.toast_ok("已重置全部出站流量");
                                        load_all();
                                    }
                                    Err(e) => ctx.toast_err(format!("重置失败: {e}")),
                                }
                            });
                        },
                        "重置全流量"
                    }
                    button { class: "btn btn-sm", onclick: move |_| load_all(), "刷新" }
                }
            }

            for (idx, ob) in outbounds_vec.clone().into_iter().enumerate() {
                {
                    let tag = ob.get("tag").and_then(|x| x.as_str()).unwrap_or("-").to_string();
                    let proto = ob.get("protocol").and_then(|x| x.as_str()).unwrap_or("-").to_string();
                    let tr = tr_map.get(&tag).cloned().unwrap_or_default();
                    let tr_tag = tag.clone();
                    let res_item = t_res.get(&tag).cloned();
                    let ob_edit = ob.clone();
                    let ob_all = outbounds_vec.clone();
                    let setting_clone = cur_bundle.xray_setting.clone();
                    rsx! {
                        div { key: "{idx}-{tag}", class: "card",
                            div { class: "card-header",
                                div {
                                    div { class: "card-title", "{tag}" }
                                    div { class: "muted mono", "协议: {proto.to_uppercase()}" }
                                }
                                if let Some(r) = res_item {
                                    span {
                                        class: if r.success { "badge badge-ok" } else { "badge badge-err" },
                                        if r.success {
                                            "{r.delay.unwrap_or(0)} ms"
                                        } else {
                                            "不可用"
                                        }
                                    }
                                }
                            }

                            div { class: "row-between muted mono",
                                span { "↑ {format_bytes(tr.up)}  ↓ {format_bytes(tr.down)}" }
                                if tr.total > 0 {
                                    span { "限额: {format_bytes(tr.total)}" }
                                }
                            }

                            div { class: "row",
                                button {
                                    class: "btn btn-sm",
                                    onclick: move |_| {
                                        form.set(OutboundForm::from_value(idx, &ob_edit));
                                        show_form.set(true);
                                    },
                                    "编辑"
                                }
                                button {
                                    class: "btn btn-sm",
                                    onclick: move |_| {
                                        let Some(api) = ctx.api() else { return };
                                        let tg = tr_tag.clone();
                                        spawn(async move {
                                            match api.reset_outbound_traffic(Some(&tg)).await {
                                                Ok(_) => {
                                                    ctx.toast_ok("已重置该出站流量");
                                                    load_all();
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
                                        let mut new_setting = setting_clone.clone();
                                        let mut new_obs = ob_all.clone();
                                        if idx < new_obs.len() {
                                            new_obs.remove(idx);
                                        }
                                        new_setting["outbounds"] = Value::Array(new_obs);
                                        spawn(async move {
                                            match api.xray_update(&new_setting, None).await {
                                                Ok(_) => {
                                                    ctx.toast_ok("出站已删除并应用");
                                                    load_all();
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

            if !cur_bundle.subscription_outbounds.is_empty() {
                div { class: "card",
                    div { class: "card-title", "订阅只读出站 ({cur_bundle.subscription_outbounds.len()})" }
                    div { class: "row",
                        for tg in cur_bundle.subscription_outbound_tags.clone() {
                            span { class: "chip mono", "{tg}" }
                        }
                    }
                }
            }
        } else if sub_tab() == "subs" {
            div { class: "card",
                div { class: "row-between",
                    div { class: "card-title", "出站订阅源管理" }
                    button {
                        class: "btn btn-primary btn-sm",
                        onclick: move |_| show_sub_form.set(true),
                        "+ 添加订阅"
                    }
                }
            }

            if subs().is_empty() {
                div { class: "card muted", "暂无出站订阅。" }
            }

            for s in subs() {
                {
                    let sid = s.id;
                    rsx! {
                        div { key: "{sid}", class: "card",
                            div { class: "card-header",
                                div {
                                    div { class: "card-title", "{s.remark}" }
                                    div { class: "muted mono", "前缀: {s.tag_prefix} | 节点数: {s.outbound_count}" }
                                }
                                span {
                                    class: if s.enabled { "badge badge-ok" } else { "badge badge-err" },
                                    if s.enabled { "启用" } else { "停用" }
                                }
                            }
                            div { class: "muted mono", "{s.url}" }
                            if !s.last_error.is_empty() {
                                div { class: "muted", style: "color: #fca5a5;", "错误: {s.last_error}" }
                            }
                            div { class: "row",
                                button {
                                    class: "btn btn-primary btn-sm",
                                    onclick: move |_| {
                                        let Some(api) = ctx.api() else { return };
                                        spawn(async move {
                                            match api.outbound_sub_refresh(sid).await {
                                                Ok(list) => {
                                                    ctx.toast_ok(format!("刷新成功，拉取 {} 个出站", list.len()));
                                                    load_all();
                                                }
                                                Err(e) => ctx.toast_err(format!("刷新失败: {e}")),
                                            }
                                        });
                                    },
                                    "立即刷新"
                                }
                                button {
                                    class: "btn btn-sm",
                                    onclick: move |_| {
                                        let Some(api) = ctx.api() else { return };
                                        spawn(async move {
                                            let _ = api.outbound_sub_move(sid, "up").await;
                                            load_all();
                                        });
                                    },
                                    "上移"
                                }
                                button {
                                    class: "btn btn-sm",
                                    onclick: move |_| {
                                        let Some(api) = ctx.api() else { return };
                                        spawn(async move {
                                            let _ = api.outbound_sub_move(sid, "down").await;
                                            load_all();
                                        });
                                    },
                                    "下移"
                                }
                                button {
                                    class: "btn btn-danger btn-sm",
                                    onclick: move |_| {
                                        let Some(api) = ctx.api() else { return };
                                        spawn(async move {
                                            match api.outbound_sub_delete(sid).await {
                                                Ok(_) => {
                                                    ctx.toast_ok("已删除订阅");
                                                    load_all();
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
        } else {
            // 定时检测状态
            div { class: "card",
                div { class: "row-between",
                    div { class: "card-title", "出站定时检测最近结果" }
                    button { class: "btn btn-sm", onclick: move |_| load_all(), "刷新" }
                }
                div { class: "muted", "上次检测时间: {format_timestamp_cn(check_status().checked_at)}" }
                if check_status().results.is_empty() {
                    div { class: "muted", "暂无定时检测记录（可在「设置 → 高级」开启出站定时检测）。" }
                }
                for r in check_status().results {
                    div { class: "row-between stat-box",
                        div {
                            div { class: "mono", "{r.tag}" }
                            if let Some(err) = r.error {
                                div { class: "muted", style: "color: #fca5a5;", "{err}" }
                            }
                        }
                        span {
                            class: if r.success { "badge badge-ok" } else { "badge badge-err" },
                            if r.success { "{r.delay.unwrap_or(0)} ms" } else { "失败" }
                        }
                    }
                }
            }
        }

        // 新建/编辑出站表单 Sheet
        if show_form() {
            div {
                class: "modal-backdrop",
                onclick: move |_| show_form.set(false),
                div {
                    class: "modal-sheet",
                    onclick: move |e| e.stop_propagation(),
                    div { class: "row-between",
                        div { class: "card-title",
                            if form().edit_index.is_some() { "编辑出站" } else { "新建出站 (13种协议)" }
                        }
                        button { class: "btn btn-sm", onclick: move |_| show_form.set(false), "关闭" }
                    }

                    label { class: "switch-row",
                        span { "高级 JSON 原始编辑" }
                        input {
                            r#type: "checkbox",
                            checked: form().raw_json_mode,
                            onchange: move |e| form.write().raw_json_mode = e.checked()
                        }
                    }

                    if form().raw_json_mode {
                        textarea {
                            class: "textarea",
                            style: "min-height: 240px;",
                            value: "{form().raw_json}",
                            oninput: move |e| form.write().raw_json = e.value()
                        }
                    } else {
                        div { class: "grid-2",
                            div { class: "field",
                                label { class: "field-label", "出站 Tag" }
                                input {
                                    class: "input",
                                    value: "{form().tag}",
                                    oninput: move |e| form.write().tag = e.value()
                                }
                            }
                            div { class: "field",
                                label { class: "field-label", "协议 (13种)" }
                                select {
                                    class: "select",
                                    value: "{form().protocol}",
                                    onchange: move |e| form.write().protocol = e.value(),
                                    for p in OUTBOUND_PROTOCOLS {
                                        option { value: "{p}", "{p.to_uppercase()}" }
                                    }
                                }
                            }
                        }

                        if !matches!(form().protocol.as_str(), "freedom" | "blackhole" | "dns") {
                            div { class: "grid-2",
                                div { class: "field",
                                    label { class: "field-label", "服务器地址 / 目标" }
                                    input {
                                        class: "input",
                                        value: "{form().address}",
                                        oninput: move |e| form.write().address = e.value()
                                    }
                                }
                                div { class: "field",
                                    label { class: "field-label", "端口" }
                                    input {
                                        class: "input",
                                        r#type: "number",
                                        value: "{form().port}",
                                        oninput: move |e| form.write().port = e.value()
                                    }
                                }
                            }
                            div { class: "field",
                                label { class: "field-label", "UUID / 密码 / SecretKey" }
                                input {
                                    class: "input mono",
                                    value: "{form().uuid_or_pass}",
                                    oninput: move |e| form.write().uuid_or_pass = e.value()
                                }
                            }
                            div { class: "grid-2",
                                div { class: "field",
                                    label { class: "field-label", "传输协议" }
                                    select {
                                        class: "select",
                                        value: "{form().network}",
                                        onchange: move |e| form.write().network = e.value(),
                                        option { value: "raw", "RAW / TCP" }
                                        option { value: "ws", "WebSocket" }
                                        option { value: "grpc", "gRPC" }
                                        option { value: "xhttp", "XHTTP" }
                                        option { value: "httpupgrade", "HTTPUpgrade" }
                                    }
                                }
                                div { class: "field",
                                    label { class: "field-label", "安全层" }
                                    select {
                                        class: "select",
                                        value: "{form().security}",
                                        onchange: move |e| form.write().security = e.value(),
                                        option { value: "none", "None" }
                                        option { value: "tls", "TLS" }
                                        option { value: "reality", "REALITY" }
                                    }
                                }
                            }
                            if form().security == "tls" || form().security == "reality" {
                                div { class: "field",
                                    label { class: "field-label", "SNI / ServerName" }
                                    input {
                                        class: "input",
                                        value: "{form().sni}",
                                        oninput: move |e| form.write().sni = e.value()
                                    }
                                }
                            }
                            if form().security == "reality" {
                                div { class: "grid-2",
                                    div { class: "field",
                                        label { class: "field-label", "PublicKey" }
                                        input {
                                            class: "input mono",
                                            value: "{form().public_key}",
                                            oninput: move |e| form.write().public_key = e.value()
                                        }
                                    }
                                    div { class: "field",
                                        label { class: "field-label", "ShortId" }
                                        input {
                                            class: "input mono",
                                            value: "{form().short_id}",
                                            oninput: move |e| form.write().short_id = e.value()
                                        }
                                    }
                                }
                            }
                        }
                    }

                    button {
                        class: "btn btn-primary btn-block",
                        onclick: move |_| {
                            let Some(api) = ctx.api() else { return };
                            let f = form();
                            match f.to_value() {
                                Ok(new_ob) => {
                                    let mut new_setting = bundle().xray_setting.clone();
                                    let mut obs = new_setting
                                        .get("outbounds")
                                        .and_then(|x| x.as_array())
                                        .cloned()
                                        .unwrap_or_default();
                                    match f.edit_index {
                                        Some(i) if i < obs.len() => obs[i] = new_ob,
                                        _ => obs.push(new_ob),
                                    }
                                    new_setting["outbounds"] = Value::Array(obs);
                                    spawn(async move {
                                        match api.xray_update(&new_setting, None).await {
                                            Ok(_) => {
                                                ctx.toast_ok("出站已保存并校验通过");
                                                show_form.set(false);
                                                load_all();
                                            }
                                            Err(e) => ctx.toast_err(format!("保存失败: {e}")),
                                        }
                                    });
                                }
                                Err(msg) => ctx.toast_err(msg),
                            }
                        },
                        "保存并应用出站"
                    }
                }
            }
        }

        // 添加出站订阅弹窗
        if show_sub_form() {
            div {
                class: "modal-backdrop",
                onclick: move |_| show_sub_form.set(false),
                div {
                    class: "modal-sheet",
                    onclick: move |e| e.stop_propagation(),
                    div { class: "row-between",
                        div { class: "card-title", "添加出站订阅" }
                        button { class: "btn btn-sm", onclick: move |_| show_sub_form.set(false), "关闭" }
                    }
                    div { class: "field",
                        label { class: "field-label", "订阅备注" }
                        input { class: "input", value: "{sub_remark}", oninput: move |e| sub_remark.set(e.value()) }
                    }
                    div { class: "field",
                        label { class: "field-label", "订阅链接 URL" }
                        input { class: "input", value: "{sub_url}", oninput: move |e| sub_url.set(e.value()) }
                    }
                    div { class: "grid-2",
                        div { class: "field",
                            label { class: "field-label", "Tag 前缀" }
                            input { class: "input", value: "{sub_prefix}", oninput: move |e| sub_prefix.set(e.value()) }
                        }
                        div { class: "field",
                            label { class: "field-label", "刷新间隔 (秒)" }
                            input { class: "input", value: "{sub_interval}", oninput: move |e| sub_interval.set(e.value()) }
                        }
                    }
                    div { class: "field",
                        label { class: "field-label", "拉取代理 (可选 http:// 或 socks5h://)" }
                        input { class: "input", value: "{sub_proxy}", oninput: move |e| sub_proxy.set(e.value()) }
                    }
                    button {
                        class: "btn btn-primary btn-block",
                        onclick: move |_| {
                            let Some(api) = ctx.api() else { return };
                            let payload = json!({
                                "remark": sub_remark().trim(),
                                "url": sub_url().trim(),
                                "tagPrefix": sub_prefix().trim(),
                                "proxyUrl": sub_proxy().trim(),
                                "updateInterval": sub_interval().trim().parse::<i64>().unwrap_or(600),
                                "enabled": true
                            });
                            spawn(async move {
                                match api.outbound_sub_create(payload).await {
                                    Ok(_) => {
                                        ctx.toast_ok("出站订阅已添加");
                                        show_sub_form.set(false);
                                        sub_remark.set(String::new());
                                        sub_url.set(String::new());
                                        load_all();
                                    }
                                    Err(e) => ctx.toast_err(format!("添加失败: {e}")),
                                }
                            });
                        },
                        "保存订阅"
                    }
                }
            }
        }
    }
}
