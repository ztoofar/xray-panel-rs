use dioxus::prelude::*;

use crate::api::{AuthSession, LumenApiClient};
use crate::state::AppCtx;
use crate::storage::{load_connection, save_connection, SavedConnection};

#[component]
pub fn LoginPage(mut ctx: AppCtx) -> Element {
    let saved = use_hook(load_connection);
    let mut server_url = use_signal(move || saved.server_url.clone());
    let mut base_path = use_signal(move || {
        if saved.base_path.is_empty() {
            "/".to_string()
        } else {
            saved.base_path.clone()
        }
    });
    let mut username = use_signal(move || saved.username.clone());
    let mut password = use_signal(String::new);
    let mut allow_insecure = use_signal(move || saved.allow_insecure_tls);
    let mut busy = use_signal(|| false);
    let mut health_hint = use_signal(String::new);

    // 首次进入尝试自动恢复已保存的会话
    use_effect(move || {
        let saved = load_connection();
        if let (Some(cookie), Some(csrf)) = (saved.session_cookie.clone(), saved.csrf_token.clone())
        {
            if !saved.server_url.is_empty() && !cookie.is_empty() {
                spawn(async move {
                    let init_sess = AuthSession {
                        session_cookie: cookie,
                        csrf_token: csrf,
                        username: saved.username.clone(),
                    };
                    if let Ok(api) = LumenApiClient::new(
                        &saved.server_url,
                        &saved.base_path,
                        saved.allow_insecure_tls,
                        Some(init_sess),
                    ) {
                        if let Ok(info) = api.check_session().await {
                            if info.authenticated {
                                ctx.username.set(info.username);
                                ctx.server_label.set(api.base_url().to_string());
                                ctx.client.set(Some(api));
                            }
                        }
                    }
                });
            }
        }
    });

    let test_health = move |_| {
        let url = server_url();
        let bp = base_path();
        let insecure = allow_insecure();
        busy.set(true);
        health_hint.set("正在检测面板连通性...".to_string());
        spawn(async move {
            match LumenApiClient::new(&url, &bp, insecure, None) {
                Ok(api) => match api.health().await {
                    Ok(h) => {
                        health_hint.set(format!("连接正常：{} v{}", h.name, h.version));
                        ctx.toast_ok(format!("面板在线 (v{})", h.version));
                    }
                    Err(e) => {
                        health_hint.set(format!("连接失败：{e}"));
                        ctx.toast_err(format!("检测失败：{e}"));
                    }
                },
                Err(e) => {
                    health_hint.set(format!("客户端初始化失败：{e}"));
                }
            }
            busy.set(false);
        });
    };

    let do_login = move |_| {
        let url = server_url();
        let bp = base_path();
        let user = username();
        let pass = password();
        let insecure = allow_insecure();
        if url.trim().is_empty() || user.trim().is_empty() || pass.is_empty() {
            ctx.toast_err("请填写服务器地址、用户名和密码");
            return;
        }
        busy.set(true);
        spawn(async move {
            match LumenApiClient::new(&url, &bp, insecure, None) {
                Ok(api) => match api.login(&user, &pass).await {
                    Ok(sess) => {
                        save_connection(&SavedConnection {
                            server_url: url,
                            base_path: bp,
                            username: sess.username.clone(),
                            allow_insecure_tls: insecure,
                            session_cookie: Some(sess.session_cookie.clone()),
                            csrf_token: Some(sess.csrf_token.clone()),
                        });
                        ctx.username.set(sess.username);
                        ctx.server_label.set(api.base_url().to_string());
                        ctx.client.set(Some(api));
                        ctx.toast_ok("登录成功");
                    }
                    Err(e) => {
                        ctx.toast_err(format!("登录失败：{e}"));
                    }
                },
                Err(e) => {
                    ctx.toast_err(format!("地址无效：{e}"));
                }
            }
            busy.set(false);
        });
    };

    rsx! {
        div { class: "login-wrap",
            div { class: "brand-hero",
                div { class: "brand-logo", "L" }
                div { style: "font-size: 22px; font-weight: 800;", "Lumen Panel" }
                div { class: "muted", "纯 Rust 安卓控制面板 (Dioxus Mobile)" }
            }

            div { class: "card",
                div { class: "field",
                    label { class: "field-label", "面板地址 (HTTP / HTTPS)" }
                    input {
                        class: "input",
                        placeholder: "例如 https://panel.example.com 或 http://1.2.3.4:2053",
                        value: "{server_url}",
                        oninput: move |e| server_url.set(e.value())
                    }
                }

                div { class: "field",
                    label { class: "field-label", "面板路径前缀 (webBasePath)" }
                    input {
                        class: "input",
                        placeholder: "默认 / ，若配置了自定义路径请填 /xxx",
                        value: "{base_path}",
                        oninput: move |e| base_path.set(e.value())
                    }
                }

                div { class: "field",
                    label { class: "field-label", "管理员用户名" }
                    input {
                        class: "input",
                        placeholder: "admin",
                        value: "{username}",
                        oninput: move |e| username.set(e.value())
                    }
                }

                div { class: "field",
                    label { class: "field-label", "管理员密码" }
                    input {
                        class: "input",
                        r#type: "password",
                        placeholder: "请输入密码",
                        value: "{password}",
                        oninput: move |e| password.set(e.value())
                    }
                }

                label { class: "switch-row",
                    span { class: "muted", "忽略自签名 HTTPS 证书校验" }
                    input {
                        r#type: "checkbox",
                        checked: allow_insecure(),
                        onchange: move |e| allow_insecure.set(e.checked())
                    }
                }

                if !health_hint().is_empty() {
                    div { class: "muted", "{health_hint}" }
                }

                div { class: "row",
                    button {
                        class: "btn",
                        style: "flex: 1;",
                        disabled: busy(),
                        onclick: test_health,
                        "检测连接"
                    }
                    button {
                        class: "btn btn-primary",
                        style: "flex: 2;",
                        disabled: busy(),
                        onclick: do_login,
                        if busy() { "连接中..." } else { "登录面板" }
                    }
                }
            }
        }
    }
}
