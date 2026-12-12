mod api;
mod components;
mod pages;
mod state;
mod storage;
mod styles;
mod utils;

use dioxus::prelude::*;
use tokio::sync::watch;

use crate::api::ws::run_traffic_ws;
use crate::components::{QrModal, ToastHost};
use crate::pages::{
    clients::ClientsPage, dashboard::DashboardPage, inbounds::InboundsPage, login::LoginPage,
    outbounds::OutboundsPage, routing::RoutingPage, settings::SettingsPage,
    xray_tools::XrayToolsPage,
};
use crate::state::{AppCtx, AppTab};
use crate::styles::APP_CSS;

fn main() {
    dioxus::launch(App);
}

#[component]
fn App() -> Element {
    let mut ctx = AppCtx::new();

    // 当已登录客户端变化时，自动启动 / 重建 `/ws` 实时速率推送任务
    use_effect(move || {
        if let Some(api) = (ctx.client)() {
            let (_stop_tx, stop_rx) = watch::channel(false);
            spawn(async move {
                run_traffic_ws(api, stop_rx, move |payload| {
                    ctx.apply_ws_payload(payload);
                })
                .await;
            });
        }
    });

    let logged_in = (ctx.client)().is_some();
    let tab = (ctx.active_tab)();

    rsx! {
        style { "{APP_CSS}" }
        ToastHost { ctx }
        QrModal { ctx }

        if !logged_in {
            LoginPage { ctx }
        } else {
            div { class: "app-shell",
                header { class: "top-bar",
                    div {
                        div { class: "top-title", "{tab.title()}" }
                        div { class: "top-sub", "{(ctx.server_label)()}  ·  {(ctx.username)()}" }
                    }
                    span {
                        class: if (ctx.ws_connected)() { "badge badge-ok" } else { "badge badge-warn" },
                        if (ctx.ws_connected)() { "WS 在线" } else { "WS 连接中" }
                    }
                }

                main { class: "content-area",
                    match tab {
                        AppTab::Dashboard => rsx! { DashboardPage { ctx } },
                        AppTab::Inbounds => rsx! { InboundsPage { ctx } },
                        AppTab::Clients => rsx! { ClientsPage { ctx } },
                        AppTab::Outbounds => rsx! { OutboundsPage { ctx } },
                        AppTab::Routing => rsx! { RoutingPage { ctx } },
                        AppTab::XrayTools => rsx! { XrayToolsPage { ctx } },
                        AppTab::Settings => rsx! { SettingsPage { ctx } },
                    }
                }

                nav { class: "bottom-nav",
                    for (item_tab, icon, label) in [
                        (AppTab::Dashboard, "◉", "状态"),
                        (AppTab::Inbounds, "⇄", "入站"),
                        (AppTab::Clients, "◎", "客户"),
                        (AppTab::Outbounds, "↗", "出站"),
                        (AppTab::Routing, "⑂", "路由"),
                        (AppTab::XrayTools, "⚡", "Xray"),
                        (AppTab::Settings, "⚙", "设置"),
                    ] {
                        button {
                            class: if tab == item_tab { "nav-item active" } else { "nav-item" },
                            onclick: move |_| ctx.active_tab.set(item_tab),
                            span { class: "nav-icon", "{icon}" }
                            span { "{label}" }
                        }
                    }
                }
            }
        }
    }
}
