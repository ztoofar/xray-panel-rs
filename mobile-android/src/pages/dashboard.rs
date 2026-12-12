use dioxus::prelude::*;

use crate::api::types::PanelLogFile;
use crate::components::{ProgressBar, TrafficChartSvg};
use crate::state::AppCtx;
use crate::utils::{format_bytes, format_speed, format_uptime, percent};

#[component]
pub fn DashboardPage(mut ctx: AppCtx) -> Element {
    let mut loading = use_signal(|| false);
    let mut show_logs = use_signal(|| false);
    let mut log_source = use_signal(|| "panel".to_string()); // panel | xray
    let mut log_file = use_signal(String::new);
    let mut log_rows = use_signal(|| 120u32);
    let mut log_lines = use_signal(Vec::<String>::new);
    let mut panel_files = use_signal(Vec::<PanelLogFile>::new);

    let mut refresh_status = move || {
        let Some(api) = ctx.api() else { return };
        loading.set(true);
        spawn(async move {
            match api.server_status().await {
                Ok(st) => ctx.server_status.set(Some(st)),
                Err(e) => ctx.toast_err(format!("获取系统状态失败: {e}")),
            }
            loading.set(false);
        });
    };

    // 定时每 5 秒刷新系统状态
    use_effect(move || {
        refresh_status();
        spawn(async move {
            loop {
                tokio::time::sleep(std::time::Duration::from_secs(5)).await;
                if let Some(api) = ctx.api() {
                    if let Ok(st) = api.server_status().await {
                        ctx.server_status.set(Some(st));
                    }
                }
            }
        });
    });

    let load_logs = move |source: String, file: String, rows: u32| {
        let Some(api) = ctx.api() else { return };
        spawn(async move {
            let f_opt = if file.is_empty() { None } else { Some(file.as_str()) };
            match api.server_logs(rows, &source, f_opt).await {
                Ok(lines) => log_lines.set(lines),
                Err(e) => ctx.toast_err(format!("读取日志失败: {e}")),
            }
        });
    };

    let open_logs = move |_| {
        show_logs.set(true);
        let src = log_source();
        let f = log_file();
        let rows = log_rows();
        load_logs(src, f, rows);
        if let Some(api) = ctx.api() {
            spawn(async move {
                if let Ok(files) = api.panel_log_files().await {
                    panel_files.set(files);
                }
            });
        }
    };

    let restart_xray = move |_| {
        let Some(api) = ctx.api() else { return };
        spawn(async move {
            match api.restart_xray().await {
                Ok(_) => {
                    ctx.toast_ok("Xray 重启指令已发送");
                    if let Ok(st) = api.server_status().await {
                        ctx.server_status.set(Some(st));
                    }
                }
                Err(e) => ctx.toast_err(format!("重启失败: {e}")),
            }
        });
    };

    let stop_xray = move |_| {
        let Some(api) = ctx.api() else { return };
        spawn(async move {
            match api.stop_xray().await {
                Ok(_) => {
                    ctx.toast_ok("Xray 已停止");
                    if let Ok(st) = api.server_status().await {
                        ctx.server_status.set(Some(st));
                    }
                }
                Err(e) => ctx.toast_err(format!("停止失败: {e}")),
            }
        });
    };

    let st = (ctx.server_status)().unwrap_or_default();
    let mem_pct = percent(st.mem.current, st.mem.total);
    let swap_pct = percent(st.swap.current, st.swap.total);
    let disk_pct = percent(st.disk.current, st.disk.total);
    let xray_running = st.xray.state == "running";
    let online_count = (ctx.online_clients)().len();

    rsx! {
        // Xray 核心状态卡片
        div { class: "card",
            div { class: "card-header",
                div {
                    div { class: "card-title", "Xray 核心状态" }
                    div { class: "muted", "版本: {st.xray.version}  |  在线客户端: {online_count}" }
                }
                span {
                    class: if xray_running { "badge badge-ok" } else { "badge badge-err" },
                    if xray_running { "运行中" } else { "已停止" }
                }
            }
            if !st.xray.error_msg.is_empty() {
                div { class: "muted", style: "color: #fca5a5;", "{st.xray.error_msg}" }
            }
            div { class: "row",
                button { class: "btn btn-primary btn-sm", onclick: restart_xray, "重启 Xray" }
                button { class: "btn btn-danger btn-sm", onclick: stop_xray, "停止 Xray" }
                button { class: "btn btn-sm", onclick: open_logs, "查看日志" }
                button {
                    class: "btn btn-sm",
                    disabled: loading(),
                    onclick: move |_| refresh_status(),
                    "刷新"
                }
            }
        }

        // 实时速率与折线图
        div { class: "card",
            div { class: "card-header",
                div { class: "card-title", "实时流量速率 (/ws)" }
                span {
                    class: if (ctx.ws_connected)() { "badge badge-ok" } else { "badge badge-warn" },
                    if (ctx.ws_connected)() { "实时推送中" } else { "等待推送" }
                }
            }
            div { class: "grid-2",
                div { class: "stat-box",
                    div { class: "stat-label", "总上行速率" }
                    div { class: "stat-value", style: "color: #34d399;", "{format_speed((ctx.total_up_speed)())}" }
                }
                div { class: "stat-box",
                    div { class: "stat-label", "总下行速率" }
                    div { class: "stat-value", style: "color: #38bdf8;", "{format_speed((ctx.total_down_speed)())}" }
                }
            }
            TrafficChartSvg { history: (ctx.speed_history)() }
        }

        // 系统资源卡片
        div { class: "card",
            div { class: "card-title", "服务器资源监控" }

            div { class: "field",
                div { class: "row-between",
                    span { "CPU ({st.cpu_cores}核 / {st.logical_pro}线程)" }
                    span { class: "mono", "{st.cpu:.1}%" }
                }
                ProgressBar { percent: st.cpu }
            }

            div { class: "field",
                div { class: "row-between",
                    span { "内存" }
                    span { class: "mono", "{format_bytes(st.mem.current as i64)} / {format_bytes(st.mem.total as i64)} ({mem_pct:.1}%)" }
                }
                ProgressBar { percent: mem_pct }
            }

            div { class: "field",
                div { class: "row-between",
                    span { "Swap" }
                    span { class: "mono", "{format_bytes(st.swap.current as i64)} / {format_bytes(st.swap.total as i64)}" }
                }
                ProgressBar { percent: swap_pct }
            }

            div { class: "field",
                div { class: "row-between",
                    span { "磁盘" }
                    span { class: "mono", "{format_bytes(st.disk.current as i64)} / {format_bytes(st.disk.total as i64)} ({disk_pct:.1}%)" }
                }
                ProgressBar { percent: disk_pct }
            }
        }

        // 网络与系统详情
        div { class: "card",
            div { class: "card-title", "网络与运行信息" }
            div { class: "grid-2",
                div { class: "stat-box",
                    div { class: "stat-label", "网卡实时速率" }
                    div { class: "mono", "↑ {format_speed(st.net_io.up)}" }
                    div { class: "mono", "↓ {format_speed(st.net_io.down)}" }
                }
                div { class: "stat-box",
                    div { class: "stat-label", "累计网络流量" }
                    div { class: "mono", "发 {format_bytes(st.net_traffic.sent as i64)}" }
                    div { class: "mono", "收 {format_bytes(st.net_traffic.recv as i64)}" }
                }
                div { class: "stat-box",
                    div { class: "stat-label", "连接数" }
                    div { class: "mono", "TCP {st.tcp_count} / UDP {st.udp_count}" }
                }
                div { class: "stat-box",
                    div { class: "stat-label", "系统负载 (1/5/15m)" }
                    div { class: "mono",
                        if st.loads.len() >= 3 {
                            "{st.loads[0]:.2} / {st.loads[1]:.2} / {st.loads[2]:.2}"
                        } else {
                            "-"
                        }
                    }
                }
            }
            div { class: "row-between muted",
                span { "系统运行: {format_uptime(st.uptime)}" }
                span { "面板内存: {format_bytes(st.app_stats.mem as i64)}" }
            }
            if !st.public_ip.ipv4.is_empty() || !st.public_ip.ipv6.is_empty() {
                div { class: "muted mono",
                    "IPv4: {st.public_ip.ipv4}  IPv6: {st.public_ip.ipv6}"
                }
            }
        }

        // 日志弹窗
        if show_logs() {
            div {
                class: "modal-backdrop",
                onclick: move |_| show_logs.set(false),
                div {
                    class: "modal-sheet",
                    onclick: move |e| e.stop_propagation(),
                    div { class: "row-between",
                        div { class: "card-title", "系统与 Xray 日志 (UTC+8)" }
                        button { class: "btn btn-sm", onclick: move |_| show_logs.set(false), "关闭" }
                    }
                    div { class: "seg-tabs",
                        button {
                            class: if log_source() == "panel" { "seg-tab active" } else { "seg-tab" },
                            onclick: move |_| {
                                log_source.set("panel".to_string());
                                log_file.set(String::new());
                                load_logs("panel".to_string(), String::new(), log_rows());
                            },
                            "面板日志"
                        }
                        button {
                            class: if log_source() == "xray" && log_file() != "access" { "seg-tab active" } else { "seg-tab" },
                            onclick: move |_| {
                                log_source.set("xray".to_string());
                                log_file.set("error".to_string());
                                load_logs("xray".to_string(), "error".to_string(), log_rows());
                            },
                            "Xray Error"
                        }
                        button {
                            class: if log_source() == "xray" && log_file() == "access" { "seg-tab active" } else { "seg-tab" },
                            onclick: move |_| {
                                log_source.set("xray".to_string());
                                log_file.set("access".to_string());
                                load_logs("xray".to_string(), "access".to_string(), log_rows());
                            },
                            "Xray Access"
                        }
                    }

                    if log_source() == "panel" && !panel_files().is_empty() {
                        div { class: "field",
                            label { class: "field-label", "历史日志文件（近 14 天）" }
                            select {
                                class: "select",
                                value: "{log_file}",
                                onchange: move |e| {
                                    let val = e.value();
                                    log_file.set(val.clone());
                                    load_logs("panel".to_string(), val, log_rows());
                                },
                                option { value: "", "当前实时日志" }
                                for f in panel_files() {
                                    option { value: "{f.name}", "{f.name} ({format_bytes(f.size as i64)})" }
                                }
                            }
                        }
                    }

                    div { class: "row-between",
                        span { class: "muted", "显示最近 {log_rows()} 行" }
                        div { class: "row",
                            button {
                                class: "btn btn-sm",
                                onclick: move |_| {
                                    log_rows.set(200);
                                    load_logs(log_source(), log_file(), 200);
                                },
                                "200行"
                            }
                            button {
                                class: "btn btn-primary btn-sm",
                                onclick: move |_| load_logs(log_source(), log_file(), log_rows()),
                                "刷新日志"
                            }
                        }
                    }

                    div { class: "log-box",
                        if log_lines().is_empty() {
                            "暂无日志内容"
                        } else {
                            "{log_lines().join(\"\\n\")}"
                        }
                    }
                }
            }
        }
    }
}
