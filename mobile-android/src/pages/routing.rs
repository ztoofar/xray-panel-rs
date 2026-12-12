use std::collections::HashMap;

use dioxus::prelude::*;
use serde_json::{json, Value};

use crate::api::types::{
    BalancerStatusItem, GeodataCategoryItem, GeodataEntryItem, GeodataFileInfo, XrayConfigBundle,
};
use crate::state::AppCtx;
use crate::utils::format_bytes;

#[component]
pub fn RoutingPage(mut ctx: AppCtx) -> Element {
    let mut sub_tab = use_signal(|| "rules".to_string()); // rules | balancers | dns | geodata
    let mut bundle = use_signal(XrayConfigBundle::default);
    let mut balancer_status = use_signal(HashMap::<String, BalancerStatusItem>::new);

    // 新增路由规则弹窗
    let mut show_rule_form = use_signal(|| false);
    let mut rule_inbound = use_signal(String::new);
    let mut rule_domain = use_signal(String::new);
    let mut rule_ip = use_signal(String::new);
    let mut rule_port = use_signal(String::new);
    let mut rule_outbound = use_signal(|| "direct".to_string());
    let mut rule_balancer = use_signal(String::new);

    // DNS & Log JSON 编辑
    let mut dns_json = use_signal(|| "{}".to_string());
    let mut log_level = use_signal(|| "warning".to_string());

    // Geodata 浏览与校验
    let mut geo_files = use_signal(Vec::<GeodataFileInfo>::new);
    let mut geo_selected_file = use_signal(String::new);
    let mut geo_query = use_signal(String::new);
    let mut geo_cats = use_signal(Vec::<GeodataCategoryItem>::new);
    let mut geo_entries = use_signal(Vec::<GeodataEntryItem>::new);
    let mut geo_selected_code = use_signal(String::new);
    let mut validate_kind = use_signal(|| "site".to_string());
    let mut validate_tokens = use_signal(String::new);
    let mut validate_result = use_signal(String::new);

    let load_all = move || {
        let Some(api) = ctx.api() else { return };
        spawn(async move {
            match api.xray_config_bundle().await {
                Ok(b) => {
                    if let Some(d) = b.xray_setting.get("dns") {
                        dns_json.set(serde_json::to_string_pretty(d).unwrap_or_else(|_| "{}".to_string()));
                    }
                    if let Some(lvl) = b
                        .xray_setting
                        .get("log")
                        .and_then(|l| l.get("loglevel"))
                        .and_then(|x| x.as_str())
                    {
                        log_level.set(lvl.to_string());
                    }
                    // 拉取 balancer 实时状态
                    let bal_tags: Vec<String> = b
                        .xray_setting
                        .get("routing")
                        .and_then(|r| r.get("balancers"))
                        .and_then(|x| x.as_array())
                        .map(|arr| {
                            arr.iter()
                                .filter_map(|i| i.get("tag").and_then(|t| t.as_str()).map(|s| s.to_string()))
                                .collect()
                        })
                        .unwrap_or_default();
                    if !bal_tags.is_empty() {
                        if let Ok(st) = api.balancer_status(&bal_tags).await {
                            balancer_status.set(st);
                        }
                    }
                    bundle.set(b);
                }
                Err(e) => ctx.toast_err(format!("加载路由配置失败: {e}")),
            }
            if let Ok(files) = api.geodata_files().await {
                if geo_selected_file().is_empty() {
                    if let Some(first) = files.first() {
                        geo_selected_file.set(first.name.clone());
                    }
                }
                geo_files.set(files);
            }
        });
    };

    use_effect(move || {
        load_all();
    });

    let cur_bundle = bundle();
    let rules_vec: Vec<Value> = cur_bundle
        .xray_setting
        .get("routing")
        .and_then(|r| r.get("rules"))
        .and_then(|x| x.as_array())
        .cloned()
        .unwrap_or_default();
    let balancers_vec: Vec<Value> = cur_bundle
        .xray_setting
        .get("routing")
        .and_then(|r| r.get("balancers"))
        .and_then(|x| x.as_array())
        .cloned()
        .unwrap_or_default();

    let bal_st = balancer_status();

    rsx! {
        div { class: "seg-tabs",
            button {
                class: if sub_tab() == "rules" { "seg-tab active" } else { "seg-tab" },
                onclick: move |_| sub_tab.set("rules".to_string()),
                "路由规则 ({rules_vec.len()})"
            }
            button {
                class: if sub_tab() == "balancers" { "seg-tab active" } else { "seg-tab" },
                onclick: move |_| sub_tab.set("balancers".to_string()),
                "负载均衡 ({balancers_vec.len()})"
            }
            button {
                class: if sub_tab() == "dns" { "seg-tab active" } else { "seg-tab" },
                onclick: move |_| sub_tab.set("dns".to_string()),
                "DNS 与日志"
            }
            button {
                class: if sub_tab() == "geodata" { "seg-tab active" } else { "seg-tab" },
                onclick: move |_| sub_tab.set("geodata".to_string()),
                "Geodata 浏览"
            }
        }

        if sub_tab() == "rules" {
            div { class: "card",
                div { class: "row-between",
                    div { class: "card-title", "Xray 路由规则" }
                    div { class: "row",
                        button {
                            class: "btn btn-primary btn-sm",
                            onclick: move |_| show_rule_form.set(true),
                            "+ 新增规则"
                        }
                        button { class: "btn btn-sm", onclick: move |_| load_all(), "刷新" }
                    }
                }
            }

            if rules_vec.is_empty() {
                div { class: "card muted", "暂无路由规则。" }
            }

            for (idx, rule) in rules_vec.clone().into_iter().enumerate() {
                {
                    let out = rule
                        .get("outboundTag")
                        .and_then(|x| x.as_str())
                        .or_else(|| rule.get("balancerTag").and_then(|x| x.as_str()))
                        .unwrap_or("-")
                        .to_string();
                    let domains = rule
                        .get("domain")
                        .and_then(|x| x.as_array())
                        .map(|a| a.iter().filter_map(|v| v.as_str()).collect::<Vec<_>>().join(", "))
                        .unwrap_or_default();
                    let ips = rule
                        .get("ip")
                        .and_then(|x| x.as_array())
                        .map(|a| a.iter().filter_map(|v| v.as_str()).collect::<Vec<_>>().join(", "))
                        .unwrap_or_default();
                    let inbs = rule
                        .get("inboundTag")
                        .and_then(|x| x.as_array())
                        .map(|a| a.iter().filter_map(|v| v.as_str()).collect::<Vec<_>>().join(", "))
                        .unwrap_or_default();
                    let rules_all = rules_vec.clone();
                    let setting_clone = cur_bundle.xray_setting.clone();
                    let setting_clone_up = setting_clone.clone();
                    let rules_all_up = rules_all.clone();
                    rsx! {
                        div { key: "{idx}", class: "card",
                            div { class: "row-between",
                                span { class: "badge badge-info", "#{idx + 1} → {out}" }
                                div { class: "row",
                                    if idx > 0 {
                                        button {
                                            class: "btn btn-sm",
                                            onclick: move |_| {
                                                let Some(api) = ctx.api() else { return };
                                                let mut ns = setting_clone_up.clone();
                                                let mut nr = rules_all_up.clone();
                                                nr.swap(idx, idx - 1);
                                                ns["routing"]["rules"] = Value::Array(nr);
                                                spawn(async move {
                                                    match api.xray_update(&ns, None).await {
                                                        Ok(_) => { ctx.toast_ok("已调整顺序"); load_all(); }
                                                        Err(e) => ctx.toast_err(format!("保存失败: {e}")),
                                                    }
                                                });
                                            },
                                            "↑"
                                        }
                                    }
                                    button {
                                        class: "btn btn-danger btn-sm",
                                        onclick: move |_| {
                                            let Some(api) = ctx.api() else { return };
                                            let mut ns = setting_clone.clone();
                                            let mut nr = rules_all.clone();
                                            nr.remove(idx);
                                            ns["routing"]["rules"] = Value::Array(nr);
                                            spawn(async move {
                                                match api.xray_update(&ns, None).await {
                                                    Ok(_) => { ctx.toast_ok("规则已删除"); load_all(); }
                                                    Err(e) => ctx.toast_err(format!("删除失败: {e}")),
                                                }
                                            });
                                        },
                                        "删除"
                                    }
                                }
                            }
                            if !inbs.is_empty() { div { class: "muted mono", "入站: {inbs}" } }
                            if !domains.is_empty() { div { class: "muted mono", "域名: {domains}" } }
                            if !ips.is_empty() { div { class: "muted mono", "IP: {ips}" } }
                        }
                    }
                }
            }
        } else if sub_tab() == "balancers" {
            div { class: "card",
                div { class: "row-between",
                    div { class: "card-title", "负载均衡器实时状态" }
                    button { class: "btn btn-sm", onclick: move |_| load_all(), "刷新状态" }
                }
            }
            if balancers_vec.is_empty() {
                div { class: "card muted", "当前未配置负载均衡器。" }
            }
            for b in balancers_vec.clone() {
                {
                    let tag = b.get("tag").and_then(|x| x.as_str()).unwrap_or("-").to_string();
                    let st = bal_st.get(&tag).cloned().unwrap_or_default();
                    let selectors: Vec<String> = b
                        .get("selector")
                        .and_then(|x| x.as_array())
                        .map(|a| a.iter().filter_map(|v| v.as_str().map(|s| s.to_string())).collect())
                        .unwrap_or_default();
                    let tag_clear = tag.clone();
                    rsx! {
                        div { key: "{tag}", class: "card",
                            div { class: "row-between",
                                div { class: "card-title", "{tag}" }
                                span {
                                    class: if st.running { "badge badge-ok" } else { "badge badge-warn" },
                                    if st.running { "运行中" } else { "未运行" }
                                }
                            }
                            div { class: "muted mono", "选择器: {selectors.join(\", \")}" }
                            div { class: "muted mono", "当前选中: {st.selected.join(\", \")}" }
                            if !st.override_target.is_empty() {
                                div { class: "row-between",
                                    span { class: "badge badge-info", "手动覆盖: {st.override_target}" }
                                    button {
                                        class: "btn btn-sm",
                                        onclick: move |_| {
                                            let Some(api) = ctx.api() else { return };
                                            let t = tag_clear.clone();
                                            spawn(async move {
                                                match api.balancer_override(&t, "").await {
                                                    Ok(_) => { ctx.toast_ok("已清除手动覆盖"); load_all(); }
                                                    Err(e) => ctx.toast_err(format!("操作失败: {e}")),
                                                }
                                            });
                                        },
                                        "清除覆盖"
                                    }
                                }
                            }
                        }
                    }
                }
            }
        } else if sub_tab() == "dns" {
            div { class: "card",
                div { class: "card-title", "Xray 日志级别" }
                select {
                    class: "select",
                    value: "{log_level}",
                    onchange: move |e| log_level.set(e.value()),
                    option { value: "debug", "debug" }
                    option { value: "info", "info" }
                    option { value: "warning", "warning" }
                    option { value: "error", "error" }
                    option { value: "none", "none" }
                }
                div { class: "card-title", style: "margin-top: 6px;", "DNS 配置 (JSON)" }
                textarea {
                    class: "textarea",
                    style: "min-height: 220px;",
                    value: "{dns_json}",
                    oninput: move |e| dns_json.set(e.value())
                }
                button {
                    class: "btn btn-primary btn-block",
                    onclick: move |_| {
                        let Some(api) = ctx.api() else { return };
                        let dns_val: Result<Value, _> = serde_json::from_str(&dns_json());
                        match dns_val {
                            Ok(dv) => {
                                let mut ns = bundle().xray_setting.clone();
                                ns["dns"] = dv;
                                if ns.get("log").is_none() || !ns["log"].is_object() {
                                    ns["log"] = json!({});
                                }
                                ns["log"]["loglevel"] = json!(log_level());
                                spawn(async move {
                                    match api.xray_update(&ns, None).await {
                                        Ok(_) => {
                                            ctx.toast_ok("DNS 与日志配置已保存");
                                            load_all();
                                        }
                                        Err(e) => ctx.toast_err(format!("保存失败: {e}")),
                                    }
                                });
                            }
                            Err(e) => ctx.toast_err(format!("DNS JSON 格式错误: {e}")),
                        }
                    },
                    "保存 DNS 与日志配置"
                }
            }
        } else {
            // Geodata 浏览与校验
            div { class: "card",
                div { class: "card-title", "Geodata 文件浏览 (geosite / geoip)" }
                select {
                    class: "select",
                    value: "{geo_selected_file}",
                    onchange: move |e| geo_selected_file.set(e.value()),
                    for f in geo_files() {
                        option { value: "{f.name}", "{f.name} ({f.kind}, {f.categories}类, {format_bytes(f.size as i64)})" }
                    }
                }
                div { class: "row",
                    input {
                        class: "input",
                        style: "flex: 1;",
                        placeholder: "搜索分类名 (如 cn / google / private)...",
                        value: "{geo_query}",
                        oninput: move |e| geo_query.set(e.value())
                    }
                    button {
                        class: "btn btn-primary btn-sm",
                        onclick: move |_| {
                            let Some(api) = ctx.api() else { return };
                            let f = geo_selected_file();
                            let q = geo_query();
                            spawn(async move {
                                match api.geodata_categories(&f, &q).await {
                                    Ok(resp) => geo_cats.set(resp.items),
                                    Err(e) => ctx.toast_err(format!("查询失败: {e}")),
                                }
                            });
                        },
                        "查询分类"
                    }
                }
                if !geo_cats().is_empty() {
                    div { class: "row",
                        for c in geo_cats() {
                            {
                                let code = c.code.clone();
                                rsx! {
                                    button {
                                        key: "{code}",
                                        class: "chip",
                                        onclick: move |_| {
                                            let Some(api) = ctx.api() else { return };
                                            let f = geo_selected_file();
                                            let cd = code.clone();
                                            geo_selected_code.set(cd.clone());
                                            spawn(async move {
                                                match api.geodata_entries(&f, &cd, "").await {
                                                    Ok(resp) => geo_entries.set(resp.items),
                                                    Err(e) => ctx.toast_err(format!("读取条目失败: {e}")),
                                                }
                                            });
                                        },
                                        "{c.code} ({c.entries})"
                                    }
                                }
                            }
                        }
                    }
                }
                if !geo_entries().is_empty() {
                    div { class: "muted", "分类 `{geo_selected_code()}` 前 {geo_entries().len()} 条:" }
                    div { class: "log-box", style: "max-height: 200px;",
                        for e in geo_entries() {
                            "[{e.kind}] {e.value}\n"
                        }
                    }
                }
            }

            div { class: "card",
                div { class: "card-title", "路由规则 Geodata Token 校验" }
                div { class: "row",
                    select {
                        class: "select",
                        style: "width: 110px;",
                        value: "{validate_kind}",
                        onchange: move |e| validate_kind.set(e.value()),
                        option { value: "site", "geosite" }
                        option { value: "ip", "geoip" }
                    }
                    input {
                        class: "input",
                        style: "flex: 1;",
                        placeholder: "如 geosite:cn,geosite:category-ads-all",
                        value: "{validate_tokens}",
                        oninput: move |e| validate_tokens.set(e.value())
                    }
                    button {
                        class: "btn btn-sm",
                        onclick: move |_| {
                            let Some(api) = ctx.api() else { return };
                            let k = validate_kind();
                            let t = validate_tokens();
                            spawn(async move {
                                match api.geodata_validate(&k, &t).await {
                                    Ok(issues) => {
                                        if issues.is_empty() {
                                            validate_result.set("校验通过：所有 Token 均有效".to_string());
                                        } else {
                                            let lines: Vec<String> = issues
                                                .into_iter()
                                                .map(|i| format!("{}: {}", i.token, i.reason))
                                                .collect();
                                            validate_result.set(lines.join(" ; "));
                                        }
                                    }
                                    Err(e) => ctx.toast_err(format!("校验失败: {e}")),
                                }
                            });
                        },
                        "校验"
                    }
                }
                if !validate_result().is_empty() {
                    div { class: "muted mono", "{validate_result}" }
                }
            }
        }

        // 新增路由规则 Sheet
        if show_rule_form() {
            div {
                class: "modal-backdrop",
                onclick: move |_| show_rule_form.set(false),
                div {
                    class: "modal-sheet",
                    onclick: move |e| e.stop_propagation(),
                    div { class: "row-between",
                        div { class: "card-title", "新增路由规则" }
                        button { class: "btn btn-sm", onclick: move |_| show_rule_form.set(false), "关闭" }
                    }
                    div { class: "field",
                        label { class: "field-label", "目标 Outbound Tag (与 Balancer 二选一)" }
                        input { class: "input", value: "{rule_outbound}", oninput: move |e| rule_outbound.set(e.value()) }
                    }
                    div { class: "field",
                        label { class: "field-label", "目标 Balancer Tag (可选)" }
                        input { class: "input", value: "{rule_balancer}", oninput: move |e| rule_balancer.set(e.value()) }
                    }
                    div { class: "field",
                        label { class: "field-label", "入站 Tags (逗号分隔，可选)" }
                        input { class: "input", value: "{rule_inbound}", oninput: move |e| rule_inbound.set(e.value()) }
                    }
                    div { class: "field",
                        label { class: "field-label", "域名规则 (逗号分隔，如 geosite:cn,domain:example.com)" }
                        input { class: "input", value: "{rule_domain}", oninput: move |e| rule_domain.set(e.value()) }
                    }
                    div { class: "field",
                        label { class: "field-label", "IP 规则 (逗号分隔，如 geoip:private,1.1.1.1)" }
                        input { class: "input", value: "{rule_ip}", oninput: move |e| rule_ip.set(e.value()) }
                    }
                    div { class: "field",
                        label { class: "field-label", "端口范围 (如 80,443 或 1000-2000，可选)" }
                        input { class: "input", value: "{rule_port}", oninput: move |e| rule_port.set(e.value()) }
                    }
                    button {
                        class: "btn btn-primary btn-block",
                        onclick: move |_| {
                            let Some(api) = ctx.api() else { return };
                            let split_csv = |s: String| -> Vec<String> {
                                s.split(',').map(|x| x.trim().to_string()).filter(|x| !x.is_empty()).collect()
                            };
                            let mut rule = json!({ "type": "field" });
                            if !rule_balancer().trim().is_empty() {
                                rule["balancerTag"] = json!(rule_balancer().trim());
                            } else {
                                rule["outboundTag"] = json!(rule_outbound().trim());
                            }
                            let inbs = split_csv(rule_inbound());
                            if !inbs.is_empty() { rule["inboundTag"] = json!(inbs); }
                            let doms = split_csv(rule_domain());
                            if !doms.is_empty() { rule["domain"] = json!(doms); }
                            let ips = split_csv(rule_ip());
                            if !ips.is_empty() { rule["ip"] = json!(ips); }
                            if !rule_port().trim().is_empty() { rule["port"] = json!(rule_port().trim()); }

                            let mut ns = bundle().xray_setting.clone();
                            let mut nr = ns
                                .get("routing")
                                .and_then(|r| r.get("rules"))
                                .and_then(|x| x.as_array())
                                .cloned()
                                .unwrap_or_default();
                            nr.push(rule);
                            if ns.get("routing").is_none() || !ns["routing"].is_object() {
                                ns["routing"] = json!({});
                            }
                            ns["routing"]["rules"] = Value::Array(nr);

                            spawn(async move {
                                match api.xray_update(&ns, None).await {
                                    Ok(_) => {
                                        ctx.toast_ok("路由规则已添加并生效");
                                        show_rule_form.set(false);
                                        load_all();
                                    }
                                    Err(e) => ctx.toast_err(format!("保存失败: {e}")),
                                }
                            });
                        },
                        "保存规则"
                    }
                }
            }
        }
    }
}
