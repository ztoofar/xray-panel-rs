use std::collections::HashMap;

use dioxus::prelude::*;
use serde_json::json;

use crate::api::types::{
    ClientRecord, InboundOption, IpLocationResp, MonthlyTrafficResp, PagedClientsResp,
};
use crate::state::AppCtx;
use crate::utils::{format_bytes, format_speed, format_timestamp_cn};

#[derive(Debug, Clone, Default)]
struct ClientFormState {
    editing_email: Option<String>,
    email: String,
    enable: bool,
    inbound_ids: Vec<i64>,
    uuid: String,
    password: String,
    flow: String,
    total_gb: String,
    expiry_days: String,
    limit_ip: String,
    group: String,
    comment: String,
    reset: String,
}

impl ClientFormState {
    fn new_default(default_inbound: Option<i64>) -> Self {
        Self {
            enable: true,
            inbound_ids: default_inbound.into_iter().collect(),
            flow: "xtls-rprx-vision".to_string(),
            total_gb: "0".to_string(),
            expiry_days: "0".to_string(),
            limit_ip: "0".to_string(),
            reset: "0".to_string(),
            ..Default::default()
        }
    }

    fn from_record(r: &ClientRecord) -> Self {
        Self {
            editing_email: Some(r.email.clone()),
            email: r.email.clone(),
            enable: r.enable,
            inbound_ids: r.inbound_ids.clone(),
            uuid: r.uuid.clone().unwrap_or_default(),
            password: r.password.clone().unwrap_or_default(),
            flow: r.flow.clone().unwrap_or_default(),
            total_gb: (r.total_gb / (1024 * 1024 * 1024)).to_string(),
            expiry_days: "0".to_string(),
            limit_ip: r.limit_ip.to_string(),
            group: r.group.clone(),
            comment: r.comment.clone(),
            reset: r.reset.to_string(),
        }
    }
}

#[component]
pub fn ClientsPage(mut ctx: AppCtx) -> Element {
    let mut paged = use_signal(PagedClientsResp::default);
    let mut inbounds_opts = use_signal(Vec::<InboundOption>::new);
    let mut loading = use_signal(|| false);
    let mut page = use_signal(|| 1usize);
    let mut search = use_signal(String::new);
    let mut filter = use_signal(|| "all".to_string());
    let mut group_filter = use_signal(|| "all".to_string());
    let mut selected_emails = use_signal(Vec::<String>::new);

    // 在线 IP 映射
    let mut online_ips = use_signal(HashMap::<String, Vec<String>>::new);
    let mut ip_loc_modal = use_signal(|| Option::<IpLocationResp>::None);

    // 月度流量弹窗
    let mut monthly_modal = use_signal(|| Option::<(String, MonthlyTrafficResp)>::None);

    // 新建/编辑弹窗
    let mut show_form = use_signal(|| false);
    let mut form = use_signal(|| ClientFormState::new_default(None));

    // 批量调整弹窗
    let mut show_bulk_adjust = use_signal(|| false);
    let mut adjust_days = use_signal(|| "30".to_string());
    let mut adjust_gb = use_signal(|| "0".to_string());

    // 导入/导出弹窗
    let mut show_io = use_signal(|| false);
    let mut io_json = use_signal(String::new);

    let mut load_data = move |p: usize, q: String, flt: String, grp: String| {
        let Some(api) = ctx.api() else { return };
        loading.set(true);
        spawn(async move {
            match api
                .clients_paged(p, 20, &q, &flt, &grp, "createdAt", "descend")
                .await
            {
                Ok(res) => paged.set(res),
                Err(e) => ctx.toast_err(format!("加载客户端失败: {e}")),
            }
            if let Ok(ips) = api.clients_online_ips().await {
                online_ips.set(ips);
            }
            loading.set(false);
        });
    };

    use_effect(move || {
        load_data(1, String::new(), "all".to_string(), "all".to_string());
        if let Some(api) = ctx.api() {
            spawn(async move {
                if let Ok(opts) = api.inbounds_options().await {
                    inbounds_opts.set(opts);
                }
            });
        }
    });

    let cur_paged = paged();
    let online_set = (ctx.online_clients)();
    let client_speeds = (ctx.client_speeds)();
    let ips_map = online_ips();
    let total_pages = (cur_paged.filtered.max(1) + cur_paged.page_size.max(1) - 1)
        / cur_paged.page_size.max(1);

    rsx! {
        // 概览统计 + 搜索筛选
        div { class: "card",
            div { class: "grid-3",
                div { class: "stat-box",
                    div { class: "stat-label", "总客户端" }
                    div { class: "stat-value", "{cur_paged.summary.total}" }
                }
                div { class: "stat-box",
                    div { class: "stat-label", "当前在线" }
                    div { class: "stat-value", style: "color: #10b981;", "{online_set.len().max(cur_paged.summary.online_count)}" }
                }
                div { class: "stat-box",
                    div { class: "stat-label", "耗尽 / 禁用" }
                    div { class: "stat-value", style: "color: #f59e0b;", "{cur_paged.summary.depleted_count} / {cur_paged.summary.deactive_count}" }
                }
            }

            div { class: "row",
                input {
                    class: "input",
                    style: "flex: 1;",
                    placeholder: "搜索 Email / 备注 / 分组...",
                    value: "{search}",
                    oninput: move |e| search.set(e.value())
                }
                button {
                    class: "btn btn-sm",
                    onclick: move |_| {
                        page.set(1);
                        load_data(1, search(), filter(), group_filter());
                    },
                    "搜索"
                }
                button {
                    class: "btn btn-primary btn-sm",
                    onclick: move |_| {
                        let first_id = inbounds_opts().first().map(|o| o.id);
                        form.set(ClientFormState::new_default(first_id));
                        show_form.set(true);
                    },
                    "+ 新建"
                }
            }

            // 状态筛选胶囊
            div { class: "seg-tabs",
                for (k, label) in [
                    ("all", "全部"),
                    ("online", "在线"),
                    ("active", "活跃"),
                    ("depleted", "耗尽"),
                    ("expiring", "将到期"),
                    ("deactive", "禁用"),
                ] {
                    button {
                        class: if filter() == k { "seg-tab active" } else { "seg-tab" },
                        onclick: move |_| {
                            filter.set(k.to_string());
                            page.set(1);
                            load_data(1, search(), k.to_string(), group_filter());
                        },
                        "{label}"
                    }
                }
            }

            if !cur_paged.groups.is_empty() {
                div { class: "row",
                    span { class: "muted", "分组:" }
                    select {
                        class: "select",
                        style: "flex: 1;",
                        value: "{group_filter}",
                        onchange: move |e| {
                            let g = e.value();
                            group_filter.set(g.clone());
                            page.set(1);
                            load_data(1, search(), filter(), g);
                        },
                        option { value: "all", "全部分组" }
                        for g in cur_paged.groups.clone() {
                            option { value: "{g}", "{g}" }
                        }
                    }
                }
            }

            // 运维快捷与批量操作栏
            div { class: "row",
                button {
                    class: "btn btn-sm",
                    onclick: move |_| {
                        let Some(api) = ctx.api() else { return };
                        spawn(async move {
                            match api.clients_export().await {
                                Ok(v) => {
                                    io_json.set(serde_json::to_string_pretty(&v).unwrap_or_default());
                                    show_io.set(true);
                                }
                                Err(e) => ctx.toast_err(format!("导出失败: {e}")),
                            }
                        });
                    },
                    "导入/导出"
                }
                button {
                    class: "btn btn-sm",
                    onclick: move |_| {
                        let Some(api) = ctx.api() else { return };
                        spawn(async move {
                            match api.clients_del_depleted().await {
                                Ok(_) => {
                                    ctx.toast_ok("已清理耗尽客户端");
                                    load_data(page(), search(), filter(), group_filter());
                                }
                                Err(e) => ctx.toast_err(format!("清理失败: {e}")),
                            }
                        });
                    },
                    "清理耗尽"
                }
                button {
                    class: "btn btn-sm",
                    onclick: move |_| {
                        let Some(api) = ctx.api() else { return };
                        spawn(async move {
                            match api.clients_del_orphans().await {
                                Ok(_) => {
                                    ctx.toast_ok("已清理孤立客户端");
                                    load_data(page(), search(), filter(), group_filter());
                                }
                                Err(e) => ctx.toast_err(format!("清理失败: {e}")),
                            }
                        });
                    },
                    "清理孤立"
                }
            }

            if !selected_emails().is_empty() {
                div { class: "row",
                    span { class: "badge badge-info", "已选 {selected_emails().len()} 项" }
                    button {
                        class: "btn btn-sm",
                        onclick: move |_| {
                            let Some(api) = ctx.api() else { return };
                            let emails = selected_emails();
                            spawn(async move {
                                match api.clients_bulk_enable(&emails).await {
                                    Ok(_) => {
                                        ctx.toast_ok("批量启用成功");
                                        selected_emails.set(vec![]);
                                        load_data(page(), search(), filter(), group_filter());
                                    }
                                    Err(e) => ctx.toast_err(format!("操作失败: {e}")),
                                }
                            });
                        },
                        "批量启用"
                    }
                    button {
                        class: "btn btn-sm",
                        onclick: move |_| {
                            let Some(api) = ctx.api() else { return };
                            let emails = selected_emails();
                            spawn(async move {
                                match api.clients_bulk_disable(&emails).await {
                                    Ok(_) => {
                                        ctx.toast_ok("批量禁用成功");
                                        selected_emails.set(vec![]);
                                        load_data(page(), search(), filter(), group_filter());
                                    }
                                    Err(e) => ctx.toast_err(format!("操作失败: {e}")),
                                }
                            });
                        },
                        "批量禁用"
                    }
                    button {
                        class: "btn btn-sm",
                        onclick: move |_| show_bulk_adjust.set(true),
                        "批量调额"
                    }
                    button {
                        class: "btn btn-danger btn-sm",
                        onclick: move |_| {
                            let Some(api) = ctx.api() else { return };
                            let emails = selected_emails();
                            spawn(async move {
                                match api.clients_bulk_del(&emails).await {
                                    Ok(_) => {
                                        ctx.toast_ok("批量删除成功");
                                        selected_emails.set(vec![]);
                                        load_data(page(), search(), filter(), group_filter());
                                    }
                                    Err(e) => ctx.toast_err(format!("操作失败: {e}")),
                                }
                            });
                        },
                        "批量删除"
                    }
                }
            }
        }

        if loading() && cur_paged.items.is_empty() {
            div { class: "card muted", "正在加载客户端列表..." }
        } else if cur_paged.items.is_empty() {
            div { class: "card muted", "没有匹配的客户端。" }
        }

        for c in cur_paged.items.clone() {
            {
                let email = c.email.clone();
                let email_sel = email.clone();
                let email_edit = c.clone();
                let email_reset = email.clone();
                let email_del = email.clone();
                let email_mon = email.clone();
                let sub_id = c.sub_id.clone();
                let is_online = online_set.contains(&email);
                let sp = client_speeds.get(&email).cloned().unwrap_or_default();
                let c_ips = ips_map.get(&email).cloned().unwrap_or_default();
                let is_checked = selected_emails().contains(&email);
                let limit_label = if c.total_gb > 0 {
                    format_bytes(c.total_gb)
                } else {
                    "无限".to_string()
                };

                rsx! {
                    div { key: "{c.id}", class: "card",
                        div { class: "card-header",
                            div { class: "row",
                                input {
                                    r#type: "checkbox",
                                    checked: is_checked,
                                    onchange: move |e| {
                                        let mut vec = selected_emails.write();
                                        if e.checked() {
                                            if !vec.contains(&email_sel) { vec.push(email_sel.clone()); }
                                        } else {
                                            vec.retain(|x| x != &email_sel);
                                        }
                                    }
                                }
                                div {
                                    div { class: "card-title", "{c.email}" }
                                    div { class: "muted",
                                        if !c.group.is_empty() { "分组: {c.group}  " }
                                        if !c.comment.is_empty() { "备注: {c.comment}" }
                                    }
                                }
                            }
                            div { class: "row",
                                if is_online {
                                    span { class: "badge badge-ok", "在线" }
                                }
                                span {
                                    class: if c.enable { "badge badge-info" } else { "badge badge-err" },
                                    if c.enable { "启用" } else { "禁用" }
                                }
                            }
                        }

                        div { class: "grid-2",
                            div { class: "stat-box",
                                div { class: "stat-label", "已用 / 限额" }
                                div { class: "mono", "{format_bytes(c.traffic.up + c.traffic.down)} / {limit_label}" }
                                div { class: "muted", "↑{format_bytes(c.traffic.up)} ↓{format_bytes(c.traffic.down)}" }
                            }
                            div { class: "stat-box",
                                div { class: "stat-label", "实时速率 & 到期" }
                                div { class: "mono", "↑{format_speed(sp.up)} ↓{format_speed(sp.down)}" }
                                div { class: "muted", "到期: {format_timestamp_cn(c.expiry_time)}" }
                            }
                        }

                        if !c_ips.is_empty() {
                            div { class: "row",
                                span { class: "muted", "在线IP:" }
                                for ip in c_ips {
                                    button {
                                        class: "chip",
                                        onclick: move |_| {
                                            let Some(api) = ctx.api() else { return };
                                            let target_ip = ip.clone();
                                            spawn(async move {
                                                match api.ip_location(&target_ip).await {
                                                    Ok(loc) => ip_loc_modal.set(Some(loc)),
                                                    Err(e) => ctx.toast_err(format!("归属地查询失败: {e}")),
                                                }
                                            });
                                        },
                                        "{ip} (查归属地)"
                                    }
                                }
                            }
                        }

                        div { class: "row",
                            button {
                                class: "btn btn-sm",
                                onclick: move |_| {
                                    form.set(ClientFormState::from_record(&email_edit));
                                    show_form.set(true);
                                },
                                "编辑"
                            }
                            if !sub_id.is_empty() {
                                button {
                                    class: "btn btn-sm",
                                    onclick: move |_| {
                                        let Some(api) = ctx.api() else { return };
                                        let sid = sub_id.clone();
                                        let title = format!("客户端分享 - {email}");
                                        spawn(async move {
                                            match api.client_sub_links(&sid).await {
                                                Ok(links) => {
                                                    if let Some(first) = links.first() {
                                                        ctx.show_qr(title, first.clone());
                                                    } else {
                                                        ctx.toast_err("该客户端暂无关联的分享链接");
                                                    }
                                                }
                                                Err(e) => ctx.toast_err(format!("获取链接失败: {e}")),
                                            }
                                        });
                                    },
                                    "二维码"
                                }
                            }
                            button {
                                class: "btn btn-sm",
                                onclick: move |_| {
                                    let Some(api) = ctx.api() else { return };
                                    let em = email_mon.clone();
                                    spawn(async move {
                                        match api.client_traffic_monthly(&em).await {
                                            Ok(m) => monthly_modal.set(Some((em, m))),
                                            Err(e) => ctx.toast_err(format!("查询月流量失败: {e}")),
                                        }
                                    });
                                },
                                "月度流量"
                            }
                            button {
                                class: "btn btn-sm",
                                onclick: move |_| {
                                    let Some(api) = ctx.api() else { return };
                                    let em = email_reset.clone();
                                    spawn(async move {
                                        match api.client_reset_traffic(&em).await {
                                            Ok(_) => {
                                                ctx.toast_ok("已重置客户端流量");
                                                load_data(page(), search(), filter(), group_filter());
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
                                    let em = email_del.clone();
                                    spawn(async move {
                                        match api.client_delete(&em).await {
                                            Ok(_) => {
                                                ctx.toast_ok("已删除客户端");
                                                load_data(page(), search(), filter(), group_filter());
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

        // 分页控制
        if total_pages > 1 {
            div { class: "row-between card",
                button {
                    class: "btn btn-sm",
                    disabled: page() <= 1,
                    onclick: move |_| {
                        let next = page().saturating_sub(1).max(1);
                        page.set(next);
                        load_data(next, search(), filter(), group_filter());
                    },
                    "上一页"
                }
                span { class: "muted", "第 {page()} / {total_pages} 页 (共 {cur_paged.filtered} 条)" }
                button {
                    class: "btn btn-sm",
                    disabled: page() >= total_pages,
                    onclick: move |_| {
                        let next = (page() + 1).min(total_pages);
                        page.set(next);
                        load_data(next, search(), filter(), group_filter());
                    },
                    "下一页"
                }
            }
        }

        // 新建/编辑客户端弹窗
        if show_form() {
            div {
                class: "modal-backdrop",
                onclick: move |_| show_form.set(false),
                div {
                    class: "modal-sheet",
                    onclick: move |e| e.stop_propagation(),
                    div { class: "row-between",
                        div { class: "card-title",
                            if form().editing_email.is_some() { "编辑客户端" } else { "新建客户端" }
                        }
                        button { class: "btn btn-sm", onclick: move |_| show_form.set(false), "关闭" }
                    }

                    div { class: "field",
                        label { class: "field-label", "客户端名称 (Email / 标识)" }
                        input {
                            class: "input",
                            disabled: form().editing_email.is_some(),
                            value: "{form().email}",
                            oninput: move |e| form.write().email = e.value()
                        }
                    }

                    div { class: "field",
                        div { class: "row-between",
                            label { class: "field-label", "UUID (VLESS / VMess)" }
                            button {
                                class: "btn btn-sm",
                                onclick: move |_| {
                                    let Some(api) = ctx.api() else { return };
                                    spawn(async move {
                                        if let Ok(u) = api.gen_uuid().await {
                                            form.write().uuid = u;
                                        }
                                    });
                                },
                                "随机生成"
                            }
                        }
                        input {
                            class: "input mono",
                            value: "{form().uuid}",
                            oninput: move |e| form.write().uuid = e.value()
                        }
                    }

                    div { class: "grid-2",
                        div { class: "field",
                            label { class: "field-label", "Flow (如 xtls-rprx-vision)" }
                            input {
                                class: "input",
                                value: "{form().flow}",
                                oninput: move |e| form.write().flow = e.value()
                            }
                        }
                        div { class: "field",
                            label { class: "field-label", "密码 (Trojan / SS / Hysteria)" }
                            input {
                                class: "input",
                                value: "{form().password}",
                                oninput: move |e| form.write().password = e.value()
                            }
                        }
                    }

                    div { class: "grid-3",
                        div { class: "field",
                            label { class: "field-label", "流量上限 (GB)" }
                            input {
                                class: "input",
                                r#type: "number",
                                value: "{form().total_gb}",
                                oninput: move |e| form.write().total_gb = e.value()
                            }
                        }
                        div { class: "field",
                            label { class: "field-label", "有效天数 (0=不限)" }
                            input {
                                class: "input",
                                r#type: "number",
                                value: "{form().expiry_days}",
                                oninput: move |e| form.write().expiry_days = e.value()
                            }
                        }
                        div { class: "field",
                            label { class: "field-label", "IP 限制" }
                            input {
                                class: "input",
                                r#type: "number",
                                value: "{form().limit_ip}",
                                oninput: move |e| form.write().limit_ip = e.value()
                            }
                        }
                    }

                    div { class: "grid-2",
                        div { class: "field",
                            label { class: "field-label", "分组" }
                            input {
                                class: "input",
                                value: "{form().group}",
                                oninput: move |e| form.write().group = e.value()
                            }
                        }
                        div { class: "field",
                            label { class: "field-label", "备注" }
                            input {
                                class: "input",
                                value: "{form().comment}",
                                oninput: move |e| form.write().comment = e.value()
                            }
                        }
                    }

                    div { class: "field",
                        label { class: "field-label", "关联入站（可多选）" }
                        div { class: "row",
                            for opt in inbounds_opts() {
                                {
                                    let oid = opt.id;
                                    let active = form().inbound_ids.contains(&oid);
                                    rsx! {
                                        button {
                                            key: "{oid}",
                                            class: if active { "seg-tab active" } else { "seg-tab" },
                                            onclick: move |_| {
                                                let mut ids = form.write().inbound_ids.clone();
                                                if ids.contains(&oid) {
                                                    ids.retain(|x| *x != oid);
                                                } else {
                                                    ids.push(oid);
                                                }
                                                form.write().inbound_ids = ids;
                                            },
                                            "{opt.remark} ({opt.protocol}:{opt.port})"
                                        }
                                    }
                                }
                            }
                        }
                    }

                    label { class: "switch-row",
                        span { "启用此客户端" }
                        input {
                            r#type: "checkbox",
                            checked: form().enable,
                            onchange: move |e| form.write().enable = e.checked()
                        }
                    }

                    button {
                        class: "btn btn-primary btn-block",
                        onclick: move |_| {
                            let Some(api) = ctx.api() else { return };
                            let f = form();
                            if f.email.trim().is_empty() {
                                ctx.toast_err("请填写客户端名称");
                                return;
                            }
                            let total_bytes = f.total_gb.trim().parse::<i64>().unwrap_or(0).max(0) * 1024 * 1024 * 1024;
                            let days = f.expiry_days.trim().parse::<i64>().unwrap_or(0);
                            let expiry_ms = if days > 0 {
                                chrono::Utc::now().timestamp_millis() + days * 86_400_000
                            } else {
                                0
                            };
                            let mut payload = json!({
                                "email": f.email.trim(),
                                "enable": f.enable,
                                "inboundIds": f.inbound_ids,
                                "totalGB": total_bytes,
                                "limitIp": f.limit_ip.trim().parse::<i64>().unwrap_or(0),
                                "group": f.group.trim(),
                                "comment": f.comment.trim(),
                                "reset": f.reset.trim().parse::<i64>().unwrap_or(0),
                            });
                            if expiry_ms > 0 {
                                payload["expiryTime"] = json!(expiry_ms);
                            }
                            if !f.uuid.trim().is_empty() {
                                payload["uuid"] = json!(f.uuid.trim());
                            }
                            if !f.flow.trim().is_empty() {
                                payload["flow"] = json!(f.flow.trim());
                            }
                            if !f.password.trim().is_empty() {
                                payload["password"] = json!(f.password.trim());
                            }

                            spawn(async move {
                                let res = match f.editing_email {
                                    Some(ref em) => api.client_update(em, payload).await,
                                    None => api.client_add(payload).await,
                                };
                                match res {
                                    Ok(_) => {
                                        ctx.toast_ok("客户端已保存");
                                        show_form.set(false);
                                        load_data(page(), search(), filter(), group_filter());
                                    }
                                    Err(e) => ctx.toast_err(format!("保存失败: {e}")),
                                }
                            });
                        },
                        "保存客户端"
                    }
                }
            }
        }

        // IP 归属地弹窗
        if let Some(loc) = ip_loc_modal() {
            div {
                class: "modal-backdrop",
                onclick: move |_| ip_loc_modal.set(None),
                div {
                    class: "modal-sheet",
                    onclick: move |e| e.stop_propagation(),
                    div { class: "row-between",
                        div { class: "card-title", "IP 归属地详情" }
                        button { class: "btn btn-sm", onclick: move |_| ip_loc_modal.set(None), "关闭" }
                    }
                    div { class: "stat-box",
                        div { class: "mono", "IP: {loc.ip}" }
                        div { "国家/地区: {loc.country} {loc.region} {loc.city}" }
                        div { "运营商: {loc.isp}" }
                        div { class: "muted", "数据源: {loc.provider}" }
                    }
                }
            }
        }

        // 月度流量弹窗
        if let Some((em, m)) = monthly_modal() {
            div {
                class: "modal-backdrop",
                onclick: move |_| monthly_modal.set(None),
                div {
                    class: "modal-sheet",
                    onclick: move |e| e.stop_propagation(),
                    div { class: "row-between",
                        div { class: "card-title", "月度流量 (UTC+8) - {em}" }
                        button { class: "btn btn-sm", onclick: move |_| monthly_modal.set(None), "关闭" }
                    }
                    if m.months.is_empty() {
                        div { class: "muted", "暂无历史月度记录" }
                    }
                    for item in m.months {
                        div { class: "row-between stat-box",
                            span { class: "mono", "{item.month}" }
                            span { class: "mono", "↑{format_bytes(item.up)}  ↓{format_bytes(item.down)}" }
                        }
                    }
                }
            }
        }

        // 批量调整弹窗
        if show_bulk_adjust() {
            div {
                class: "modal-backdrop",
                onclick: move |_| show_bulk_adjust.set(false),
                div {
                    class: "modal-sheet",
                    onclick: move |e| e.stop_propagation(),
                    div { class: "row-between",
                        div { class: "card-title", "批量调整流量与天数" }
                        button { class: "btn btn-sm", onclick: move |_| show_bulk_adjust.set(false), "关闭" }
                    }
                    div { class: "grid-2",
                        div { class: "field",
                            label { class: "field-label", "增减天数 (可负数)" }
                            input {
                                class: "input",
                                r#type: "number",
                                value: "{adjust_days}",
                                oninput: move |e| adjust_days.set(e.value())
                            }
                        }
                        div { class: "field",
                            label { class: "field-label", "增减流量 (GB, 可负数)" }
                            input {
                                class: "input",
                                r#type: "number",
                                value: "{adjust_gb}",
                                oninput: move |e| adjust_gb.set(e.value())
                            }
                        }
                    }
                    button {
                        class: "btn btn-primary btn-block",
                        onclick: move |_| {
                            let Some(api) = ctx.api() else { return };
                            let emails = selected_emails();
                            let d = adjust_days().trim().parse::<i64>().unwrap_or(0);
                            let b = adjust_gb().trim().parse::<i64>().unwrap_or(0) * 1024 * 1024 * 1024;
                            spawn(async move {
                                match api.clients_bulk_adjust(&emails, d, b).await {
                                    Ok(_) => {
                                        ctx.toast_ok("批量调整完成");
                                        show_bulk_adjust.set(false);
                                        selected_emails.set(vec![]);
                                        load_data(page(), search(), filter(), group_filter());
                                    }
                                    Err(e) => ctx.toast_err(format!("调整失败: {e}")),
                                }
                            });
                        },
                        "确认调整"
                    }
                }
            }
        }

        // 导入/导出弹窗
        if show_io() {
            div {
                class: "modal-backdrop",
                onclick: move |_| show_io.set(false),
                div {
                    class: "modal-sheet",
                    onclick: move |e| e.stop_propagation(),
                    div { class: "row-between",
                        div { class: "card-title", "客户端 JSON 导入 / 导出" }
                        button { class: "btn btn-sm", onclick: move |_| show_io.set(false), "关闭" }
                    }
                    textarea {
                        class: "textarea",
                        style: "min-height: 220px;",
                        value: "{io_json}",
                        oninput: move |e| io_json.set(e.value())
                    }
                    button {
                        class: "btn btn-primary btn-block",
                        onclick: move |_| {
                            let Some(api) = ctx.api() else { return };
                            let raw = io_json();
                            spawn(async move {
                                match api.clients_import(&raw).await {
                                    Ok(_) => {
                                        ctx.toast_ok("客户端导入完成");
                                        show_io.set(false);
                                        load_data(page(), search(), filter(), group_filter());
                                    }
                                    Err(e) => ctx.toast_err(format!("导入失败: {e}")),
                                }
                            });
                        },
                        "导入以上 JSON"
                    }
                }
            }
        }
    }
}
