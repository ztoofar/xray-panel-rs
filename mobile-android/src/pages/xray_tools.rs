use dioxus::prelude::*;

use crate::state::AppCtx;

#[component]
pub fn XrayToolsPage(mut ctx: AppCtx) -> Element {
    let mut versions = use_signal(Vec::<String>::new);
    let mut selected_ver = use_signal(String::new);
    let mut busy = use_signal(|| false);

    let mut config_json = use_signal(String::new);
    let mut tool_output = use_signal(String::new);

    let mut ech_sni = use_signal(|| "example.com".to_string());
    let mut cert_file = use_signal(String::new);
    let mut remote_server = use_signal(|| "www.microsoft.com:443".to_string());

    let load_versions = move || {
        let Some(api) = ctx.api() else { return };
        spawn(async move {
            if let Ok(list) = api.xray_versions().await {
                if selected_ver().is_empty() {
                    if let Some(first) = list.first() {
                        selected_ver.set(first.clone());
                    }
                }
                versions.set(list);
            }
        });
    };

    use_effect(move || {
        load_versions();
    });

    rsx! {
        // Xray 版本管理与 Geofiles 更新
        div { class: "card",
            div { class: "card-title", "Xray 核心版本与 Geodata 更新" }
            div { class: "row",
                select {
                    class: "select",
                    style: "flex: 1;",
                    value: "{selected_ver}",
                    onchange: move |e| selected_ver.set(e.value()),
                    if versions().is_empty() {
                        option { value: "", "点击刷新拉取版本列表" }
                    }
                    for v in versions() {
                        option { value: "{v}", "{v}" }
                    }
                }
                button {
                    class: "btn btn-sm",
                    onclick: move |_| load_versions(),
                    "拉取版本"
                }
            }
            div { class: "row",
                button {
                    class: "btn btn-primary btn-sm",
                    disabled: busy() || selected_ver().is_empty(),
                    onclick: move |_| {
                        let Some(api) = ctx.api() else { return };
                        let ver = selected_ver();
                        busy.set(true);
                        spawn(async move {
                            match api.install_xray(&ver).await {
                                Ok(_) => ctx.toast_ok(format!("Xray {ver} 安装完成")),
                                Err(e) => ctx.toast_err(format!("安装失败: {e}")),
                            }
                            busy.set(false);
                        });
                    },
                    if busy() { "执行中..." } else { "安装 / 切换选中版本" }
                }
                button {
                    class: "btn btn-sm",
                    disabled: busy(),
                    onclick: move |_| {
                        let Some(api) = ctx.api() else { return };
                        busy.set(true);
                        spawn(async move {
                            match api.update_geofile(None).await {
                                Ok(_) => ctx.toast_ok("Geofile (geosite/geoip) 更新完成"),
                                Err(e) => ctx.toast_err(format!("更新失败: {e}")),
                            }
                            busy.set(false);
                        });
                    },
                    "更新全部 Geofile"
                }
            }
        }

        // 密钥与后量子/TLS 工具箱
        div { class: "card",
            div { class: "card-title", "密钥与证书工具箱" }
            div { class: "row",
                button {
                    class: "btn btn-sm",
                    onclick: move |_| {
                        let Some(api) = ctx.api() else { return };
                        spawn(async move {
                            match api.gen_uuid().await {
                                Ok(u) => tool_output.set(format!("UUID:\n{u}")),
                                Err(e) => ctx.toast_err(format!("生成失败: {e}")),
                            }
                        });
                    },
                    "UUID"
                }
                button {
                    class: "btn btn-sm",
                    onclick: move |_| {
                        let Some(api) = ctx.api() else { return };
                        spawn(async move {
                            match api.gen_x25519().await {
                                Ok(p) => tool_output.set(format!("x25519:\nPrivateKey: {}\nPublicKey: {}", p.private_key, p.public_key)),
                                Err(e) => ctx.toast_err(format!("生成失败: {e}")),
                            }
                        });
                    },
                    "x25519"
                }
                button {
                    class: "btn btn-sm",
                    onclick: move |_| {
                        let Some(api) = ctx.api() else { return };
                        spawn(async move {
                            match api.gen_mldsa65().await {
                                Ok(p) => tool_output.set(format!("ML-DSA-65:\nSeed: {}\nVerify: {}", p.seed, p.verify)),
                                Err(e) => ctx.toast_err(format!("生成失败: {e}")),
                            }
                        });
                    },
                    "ML-DSA-65"
                }
                button {
                    class: "btn btn-sm",
                    onclick: move |_| {
                        let Some(api) = ctx.api() else { return };
                        spawn(async move {
                            match api.gen_mlkem768().await {
                                Ok(p) => tool_output.set(format!("ML-KEM-768:\nSeed: {}\nClient: {}", p.seed, p.client)),
                                Err(e) => ctx.toast_err(format!("生成失败: {e}")),
                            }
                        });
                    },
                    "ML-KEM-768"
                }
                button {
                    class: "btn btn-sm",
                    onclick: move |_| {
                        let Some(api) = ctx.api() else { return };
                        spawn(async move {
                            match api.gen_vless_enc().await {
                                Ok(v) => tool_output.set(serde_json::to_string_pretty(&v).unwrap_or_default()),
                                Err(e) => ctx.toast_err(format!("生成失败: {e}")),
                            }
                        });
                    },
                    "VLESS Enc"
                }
            }

            div { class: "row",
                input {
                    class: "input",
                    style: "flex: 1;",
                    placeholder: "ECH SNI (如 example.com)",
                    value: "{ech_sni}",
                    oninput: move |e| ech_sni.set(e.value())
                }
                button {
                    class: "btn btn-sm",
                    onclick: move |_| {
                        let Some(api) = ctx.api() else { return };
                        let sni = ech_sni();
                        spawn(async move {
                            match api.gen_ech_cert(&sni).await {
                                Ok(p) => tool_output.set(format!("ECH ConfigList:\n{}\n\nECH ServerKeys:\n{}", p.ech_config_list, p.ech_server_keys)),
                                Err(e) => ctx.toast_err(format!("生成失败: {e}")),
                            }
                        });
                    },
                    "生成 ECH"
                }
            }

            div { class: "row",
                input {
                    class: "input",
                    style: "flex: 1;",
                    placeholder: "本地证书文件路径 (SHA-256)",
                    value: "{cert_file}",
                    oninput: move |e| cert_file.set(e.value())
                }
                button {
                    class: "btn btn-sm",
                    onclick: move |_| {
                        let Some(api) = ctx.api() else { return };
                        let cf = cert_file();
                        spawn(async move {
                            match api.get_cert_hash(&cf, "").await {
                                Ok(h) => tool_output.set(format!("本地证书 SHA-256:\n{}", h.join("\n"))),
                                Err(e) => ctx.toast_err(format!("计算失败: {e}")),
                            }
                        });
                    },
                    "算本地哈希"
                }
            }

            div { class: "row",
                input {
                    class: "input",
                    style: "flex: 1;",
                    placeholder: "远端 TLS 地址 (host:port)",
                    value: "{remote_server}",
                    oninput: move |e| remote_server.set(e.value())
                }
                button {
                    class: "btn btn-sm",
                    onclick: move |_| {
                        let Some(api) = ctx.api() else { return };
                        let srv = remote_server();
                        spawn(async move {
                            match api.get_remote_cert_hash(&srv, false).await {
                                Ok(h) => tool_output.set(format!("远端证书 SHA-256:\n{}", h.join("\n"))),
                                Err(e) => ctx.toast_err(format!("获取失败: {e}")),
                            }
                        });
                    },
                    "算远端哈希"
                }
            }

            if !tool_output().is_empty() {
                textarea {
                    class: "textarea",
                    style: "min-height: 120px;",
                    readonly: true,
                    value: "{tool_output}"
                }
            }
        }

        // 完整 Xray 配置校验与预览
        div { class: "card",
            div { class: "row-between",
                div { class: "card-title", "Xray 最终生成配置" }
                div { class: "row",
                    button {
                        class: "btn btn-sm",
                        onclick: move |_| {
                            let Some(api) = ctx.api() else { return };
                            spawn(async move {
                                match api.test_xray_config().await {
                                    Ok(_) => ctx.toast_ok("xray run -test 校验通过"),
                                    Err(e) => ctx.toast_err(format!("校验失败: {e}")),
                                }
                            });
                        },
                        "校验配置 (-test)"
                    }
                    button {
                        class: "btn btn-primary btn-sm",
                        onclick: move |_| {
                            let Some(api) = ctx.api() else { return };
                            spawn(async move {
                                match api.get_config_json().await {
                                    Ok(v) => config_json.set(serde_json::to_string_pretty(&v).unwrap_or_default()),
                                    Err(e) => ctx.toast_err(format!("读取失败: {e}")),
                                }
                            });
                        },
                        "查看完整 JSON"
                    }
                }
            }
            if !config_json().is_empty() {
                div { class: "log-box", style: "max-height: 300px;", "{config_json}" }
            }
        }
    }
}
