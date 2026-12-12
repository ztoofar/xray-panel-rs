use dioxus::prelude::*;
use serde_json::{json, Value};

use crate::api::types::PanelUpdateCheck;
use crate::state::AppCtx;
use crate::storage::clear_session;

fn val_str(v: &Value, key: &str) -> String {
    match v.get(key) {
        Some(Value::String(s)) => s.clone(),
        Some(Value::Number(n)) => n.to_string(),
        Some(Value::Bool(b)) => b.to_string(),
        _ => String::new(),
    }
}

fn val_bool(v: &Value, key: &str) -> bool {
    match v.get(key) {
        Some(Value::Bool(b)) => *b,
        Some(Value::String(s)) => s == "true" || s == "1",
        Some(Value::Number(n)) => n.as_i64().unwrap_or(0) != 0,
        _ => false,
    }
}

#[component]
pub fn SettingsPage(mut ctx: AppCtx) -> Element {
    let mut sub_tab = use_signal(|| "general".to_string()); // general | advanced | env | security
    let mut raw = use_signal(|| Value::Object(serde_json::Map::new()));
    let mut saving = use_signal(|| false);

    // 常规设置字段
    let mut web_listen = use_signal(String::new);
    let mut web_port = use_signal(String::new);
    let mut web_base_path = use_signal(String::new);
    let mut node_address = use_signal(String::new);
    let mut session_max_age = use_signal(String::new);
    let mut page_size = use_signal(String::new);
    let mut traffic_poll_secs = use_signal(String::new);
    let mut login_webhook = use_signal(String::new);

    // 高级设置字段
    let mut out_check_enabled = use_signal(|| false);
    let mut out_check_tags = use_signal(String::new);
    let mut out_check_interval = use_signal(|| "15".to_string());
    let mut ip_data_cloud_key = use_signal(String::new);

    // 运行环境字段
    let mut xray_bin = use_signal(String::new);
    let mut xray_config = use_signal(String::new);
    let mut xray_api_addr = use_signal(String::new);
    let mut xray_log_file = use_signal(String::new);
    let mut update_proxy = use_signal(String::new);
    let mut secure_cookie = use_signal(|| false);

    // 安全修改密码字段
    let mut old_user = use_signal(|| (ctx.username)());
    let mut old_pass = use_signal(String::new);
    let mut new_user = use_signal(String::new);
    let mut new_pass = use_signal(String::new);

    // 面板更新
    let mut update_info = use_signal(|| Option::<PanelUpdateCheck>::None);
    let mut backup_hint = use_signal(String::new);

    let load_settings = move || {
        let Some(api) = ctx.api() else { return };
        spawn(async move {
            match api.settings_all().await {
                Ok(v) => {
                    web_listen.set(val_str(&v, "webListen"));
                    web_port.set(val_str(&v, "webPort"));
                    web_base_path.set(val_str(&v, "webBasePath"));
                    node_address.set(val_str(&v, "nodeAddress"));
                    session_max_age.set(val_str(&v, "sessionMaxAge"));
                    page_size.set(val_str(&v, "pageSize"));
                    traffic_poll_secs.set(val_str(&v, "trafficPollSecs"));
                    login_webhook.set(val_str(&v, "loginNotifyWebhook"));

                    out_check_enabled.set(val_bool(&v, "outboundCheckEnabled"));
                    out_check_tags.set(val_str(&v, "outboundCheckTags"));
                    out_check_interval.set(val_str(&v, "outboundCheckIntervalMinutes"));
                    ip_data_cloud_key.set(val_str(&v, "ipDataCloudKey"));

                    xray_bin.set(val_str(&v, "xrayBin"));
                    xray_config.set(val_str(&v, "xrayConfig"));
                    xray_api_addr.set(val_str(&v, "xrayApiAddr"));
                    xray_log_file.set(val_str(&v, "xrayLogFile"));
                    update_proxy.set(val_str(&v, "updateProxy"));
                    secure_cookie.set(val_bool(&v, "secureCookie"));

                    raw.set(v);
                }
                Err(e) => ctx.toast_err(format!("读取面板设置失败: {e}")),
            }
        });
    };

    use_effect(move || {
        load_settings();
    });

    let save_settings = move |_| {
        let Some(api) = ctx.api() else { return };
        saving.set(true);
        let mut obj = raw().as_object().cloned().unwrap_or_default();
        obj.insert("webListen".into(), json!(web_listen().trim()));
        obj.insert("webPort".into(), json!(web_port().trim().parse::<i64>().unwrap_or(2053)));
        obj.insert("webBasePath".into(), json!(web_base_path().trim()));
        obj.insert("nodeAddress".into(), json!(node_address().trim()));
        obj.insert("sessionMaxAge".into(), json!(session_max_age().trim().parse::<i64>().unwrap_or(360)));
        obj.insert("pageSize".into(), json!(page_size().trim().parse::<i64>().unwrap_or(25)));
        obj.insert("trafficPollSecs".into(), json!(traffic_poll_secs().trim().parse::<i64>().unwrap_or(5)));
        obj.insert("loginNotifyWebhook".into(), json!(login_webhook().trim()));

        obj.insert("outboundCheckEnabled".into(), json!(out_check_enabled()));
        obj.insert("outboundCheckTags".into(), json!(out_check_tags().trim()));
        obj.insert("outboundCheckIntervalMinutes".into(), json!(out_check_interval().trim().parse::<i64>().unwrap_or(15)));
        obj.insert("ipDataCloudKey".into(), json!(ip_data_cloud_key().trim()));

        obj.insert("xrayBin".into(), json!(xray_bin().trim()));
        obj.insert("xrayConfig".into(), json!(xray_config().trim()));
        obj.insert("xrayApiAddr".into(), json!(xray_api_addr().trim()));
        obj.insert("xrayLogFile".into(), json!(xray_log_file().trim()));
        obj.insert("updateProxy".into(), json!(update_proxy().trim()));
        obj.insert("secureCookie".into(), json!(secure_cookie()));

        spawn(async move {
            match api.settings_update(Value::Object(obj)).await {
                Ok(_) => ctx.toast_ok("面板设置已保存（部分项需重启面板生效）"),
                Err(e) => ctx.toast_err(format!("保存失败: {e}")),
            }
            saving.set(false);
        });
    };

    rsx! {
        div { class: "seg-tabs",
            button {
                class: if sub_tab() == "general" { "seg-tab active" } else { "seg-tab" },
                onclick: move |_| sub_tab.set("general".to_string()),
                "常规"
            }
            button {
                class: if sub_tab() == "advanced" { "seg-tab active" } else { "seg-tab" },
                onclick: move |_| sub_tab.set("advanced".to_string()),
                "高级"
            }
            button {
                class: if sub_tab() == "env" { "seg-tab active" } else { "seg-tab" },
                onclick: move |_| sub_tab.set("env".to_string()),
                "运行环境"
            }
            button {
                class: if sub_tab() == "security" { "seg-tab active" } else { "seg-tab" },
                onclick: move |_| sub_tab.set("security".to_string()),
                "安全与备份"
            }
        }

        if sub_tab() == "general" {
            div { class: "card",
                div { class: "card-title", "常规设置" }
                div { class: "grid-2",
                    div { class: "field",
                        label { class: "field-label", "监听地址" }
                        input { class: "input", value: "{web_listen}", oninput: move |e| web_listen.set(e.value()) }
                    }
                    div { class: "field",
                        label { class: "field-label", "监听端口" }
                        input { class: "input", r#type: "number", value: "{web_port}", oninput: move |e| web_port.set(e.value()) }
                    }
                }
                div { class: "grid-2",
                    div { class: "field",
                        label { class: "field-label", "面板路径 (webBasePath)" }
                        input { class: "input", value: "{web_base_path}", oninput: move |e| web_base_path.set(e.value()) }
                    }
                    div { class: "field",
                        label { class: "field-label", "节点地址 (分享链接用)" }
                        input { class: "input", value: "{node_address}", oninput: move |e| node_address.set(e.value()) }
                    }
                }
                div { class: "grid-3",
                    div { class: "field",
                        label { class: "field-label", "会话时长(分)" }
                        input { class: "input", value: "{session_max_age}", oninput: move |e| session_max_age.set(e.value()) }
                    }
                    div { class: "field",
                        label { class: "field-label", "分页大小" }
                        input { class: "input", value: "{page_size}", oninput: move |e| page_size.set(e.value()) }
                    }
                    div { class: "field",
                        label { class: "field-label", "流量轮询(秒)" }
                        input { class: "input", value: "{traffic_poll_secs}", oninput: move |e| traffic_poll_secs.set(e.value()) }
                    }
                }
                div { class: "field",
                    label { class: "field-label", "企业微信 Webhook 通知地址" }
                    input { class: "input", value: "{login_webhook}", oninput: move |e| login_webhook.set(e.value()) }
                }
                button {
                    class: "btn btn-primary btn-block",
                    disabled: saving(),
                    onclick: save_settings,
                    if saving() { "保存中..." } else { "保存常规设置" }
                }
            }

            // 面板在线更新
            div { class: "card",
                div { class: "card-title", "面板在线更新" }
                div { class: "row",
                    button {
                        class: "btn btn-sm",
                        onclick: move |_| {
                            let Some(api) = ctx.api() else { return };
                            spawn(async move {
                                match api.panel_update_check().await {
                                    Ok(info) => update_info.set(Some(info)),
                                    Err(e) => ctx.toast_err(format!("检查更新失败: {e}")),
                                }
                            });
                        },
                        "检查更新"
                    }
                    button {
                        class: "btn btn-sm",
                        onclick: move |_| {
                            let Some(api) = ctx.api() else { return };
                            spawn(async move {
                                match api.restart_panel().await {
                                    Ok(_) => ctx.toast_ok("面板正在重启..."),
                                    Err(e) => ctx.toast_err(format!("重启失败: {e}")),
                                }
                            });
                        },
                        "重启面板"
                    }
                }
                if let Some(info) = update_info() {
                    div { class: "stat-box",
                        div { "当前版本: v{info.current}  |  最新版本: v{info.latest}" }
                        if info.update_available {
                            button {
                                class: "btn btn-success btn-sm",
                                onclick: move |_| {
                                    let Some(api) = ctx.api() else { return };
                                    spawn(async move {
                                        match api.panel_update_run().await {
                                            Ok(r) => ctx.toast_ok(format!("已更新到 v{}（正在重启: {}）", r.latest, r.restarting)),
                                            Err(e) => ctx.toast_err(format!("更新失败: {e}")),
                                        }
                                    });
                                },
                                "立即更新面板"
                            }
                        } else {
                            div { class: "muted", "已是最新版本。" }
                        }
                    }
                }
            }
        } else if sub_tab() == "advanced" {
            div { class: "card",
                div { class: "card-title", "高级功能配置" }
                label { class: "switch-row",
                    span { "开启出站真实连接定时检测" }
                    input {
                        r#type: "checkbox",
                        checked: out_check_enabled(),
                        onchange: move |e| out_check_enabled.set(e.checked())
                    }
                }
                div { class: "field",
                    label { class: "field-label", "检测目标出站 Tags (逗号分隔)" }
                    input { class: "input", value: "{out_check_tags}", oninput: move |e| out_check_tags.set(e.value()) }
                }
                div { class: "field",
                    label { class: "field-label", "检测间隔 (1-1440 分钟)" }
                    input { class: "input", r#type: "number", value: "{out_check_interval}", oninput: move |e| out_check_interval.set(e.value()) }
                }
                div { class: "field",
                    label { class: "field-label", "IP数据云 API Key (可选高精度归属地)" }
                    input { class: "input", value: "{ip_data_cloud_key}", oninput: move |e| ip_data_cloud_key.set(e.value()) }
                }
                button {
                    class: "btn btn-primary btn-block",
                    disabled: saving(),
                    onclick: save_settings,
                    "保存高级设置"
                }
            }
        } else if sub_tab() == "env" {
            div { class: "card",
                div { class: "card-title", "运行环境路径与代理" }
                div { class: "field",
                    label { class: "field-label", "Xray 二进制路径" }
                    input { class: "input mono", value: "{xray_bin}", oninput: move |e| xray_bin.set(e.value()) }
                }
                div { class: "field",
                    label { class: "field-label", "Xray 配置文件路径" }
                    input { class: "input mono", value: "{xray_config}", oninput: move |e| xray_config.set(e.value()) }
                }
                div { class: "field",
                    label { class: "field-label", "Xray gRPC API 地址" }
                    input { class: "input mono", value: "{xray_api_addr}", oninput: move |e| xray_api_addr.set(e.value()) }
                }
                div { class: "field",
                    label { class: "field-label", "Xray 日志文件路径" }
                    input { class: "input mono", value: "{xray_log_file}", oninput: move |e| xray_log_file.set(e.value()) }
                }
                div { class: "field",
                    label { class: "field-label", "更新代理 (http:// 或 socks5h://)" }
                    input { class: "input mono", value: "{update_proxy}", oninput: move |e| update_proxy.set(e.value()) }
                }
                label { class: "switch-row",
                    span { "启用 Secure Cookie (仅 HTTPS 反代后开启)" }
                    input {
                        r#type: "checkbox",
                        checked: secure_cookie(),
                        onchange: move |e| secure_cookie.set(e.checked())
                    }
                }
                button {
                    class: "btn btn-primary btn-block",
                    disabled: saving(),
                    onclick: save_settings,
                    "保存运行环境设置"
                }
            }
        } else {
            // 安全与备份
            div { class: "card",
                div { class: "card-title", "修改管理员凭据" }
                div { class: "grid-2",
                    div { class: "field",
                        label { class: "field-label", "当前用户名" }
                        input { class: "input", value: "{old_user}", oninput: move |e| old_user.set(e.value()) }
                    }
                    div { class: "field",
                        label { class: "field-label", "当前密码" }
                        input { class: "input", r#type: "password", value: "{old_pass}", oninput: move |e| old_pass.set(e.value()) }
                    }
                }
                div { class: "grid-2",
                    div { class: "field",
                        label { class: "field-label", "新用户名 (可选)" }
                        input { class: "input", value: "{new_user}", oninput: move |e| new_user.set(e.value()) }
                    }
                    div { class: "field",
                        label { class: "field-label", "新密码 (可选)" }
                        input { class: "input", r#type: "password", value: "{new_pass}", oninput: move |e| new_pass.set(e.value()) }
                    }
                }
                button {
                    class: "btn btn-primary btn-block",
                    onclick: move |_| {
                        let Some(api) = ctx.api() else { return };
                        let ou = old_user();
                        let op = old_pass();
                        let nu = new_user();
                        let np = new_pass();
                        spawn(async move {
                            match api.update_user(&ou, &op, &nu, &np).await {
                                Ok(_) => {
                                    ctx.toast_ok("凭据已更新，请重新登录");
                                    clear_session();
                                    ctx.client.set(None);
                                }
                                Err(e) => ctx.toast_err(format!("修改失败: {e}")),
                            }
                        });
                    },
                    "更新管理员账号密码"
                }
            }

            div { class: "card",
                div { class: "card-title", "数据库备份与会话管理" }
                div { class: "row",
                    button {
                        class: "btn btn-sm",
                        onclick: move |_| {
                            let Some(api) = ctx.api() else { return };
                            spawn(async move {
                                match api.download_db().await {
                                    Ok(bytes) => {
                                        let dir = dirs::download_dir()
                                            .or_else(dirs::data_local_dir)
                                            .unwrap_or_else(|| std::path::PathBuf::from("."));
                                        let filename = format!(
                                            "xray-panel-backup-{}.db",
                                            chrono::Local::now().format("%Y%m%d-%H%M%S")
                                        );
                                        let path = dir.join(filename);
                                        match std::fs::write(&path, &bytes) {
                                            Ok(_) => {
                                                let msg = format!("已备份 ({} 字节) 到 {}", bytes.len(), path.display());
                                                backup_hint.set(msg.clone());
                                                ctx.toast_ok("数据库备份已保存");
                                            }
                                            Err(e) => ctx.toast_err(format!("写入本地失败: {e}")),
                                        }
                                    }
                                    Err(e) => ctx.toast_err(format!("下载数据库失败: {e}")),
                                }
                            });
                        },
                        "备份下载 SQLite 数据库"
                    }
                    button {
                        class: "btn btn-danger btn-sm",
                        onclick: move |_| {
                            let api_opt = ctx.api();
                            spawn(async move {
                                if let Some(api) = api_opt {
                                    let _ = api.logout().await;
                                }
                                clear_session();
                                ctx.client.set(None);
                                ctx.ws_connected.set(false);
                                ctx.toast_ok("已退出登录");
                            });
                        },
                        "退出登录"
                    }
                }
                if !backup_hint().is_empty() {
                    div { class: "muted mono", "{backup_hint}" }
                }
            }
        }
    }
}
