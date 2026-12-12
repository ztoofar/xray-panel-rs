use std::collections::VecDeque;

use dioxus::prelude::*;

use crate::state::{AppCtx, TrafficPoint};
use crate::utils::{format_speed, generate_qr_svg};

#[component]
pub fn ToastHost(ctx: AppCtx) -> Element {
    let toasts = (ctx.toasts)();
    if toasts.is_empty() {
        return rsx! {};
    }
    rsx! {
        div { class: "toast-host",
            for t in toasts {
                div {
                    key: "{t.id}",
                    class: if t.is_error { "toast-item toast-err" } else { "toast-item toast-ok" },
                    "{t.text}"
                }
            }
        }
    }
}

#[component]
pub fn QrModal(mut ctx: AppCtx) -> Element {
    let Some((title, content)) = (ctx.qr_modal)() else {
        return rsx! {};
    };
    let svg_html = generate_qr_svg(&content).unwrap_or_else(|e| format!("<p>生成失败: {e}</p>"));

    rsx! {
        div {
            class: "modal-backdrop",
            onclick: move |_| ctx.qr_modal.set(None),
            div {
                class: "modal-sheet",
                onclick: move |e| e.stop_propagation(),
                div { class: "row-between",
                    div { class: "card-title", "{title}" }
                    button {
                        class: "btn btn-sm",
                        onclick: move |_| ctx.qr_modal.set(None),
                        "关闭"
                    }
                }
                div {
                    class: "qr-box",
                    dangerous_inner_html: "{svg_html}"
                }
                div { class: "field",
                    div { class: "field-label", "分享链接（长按可全选复制）" }
                    textarea {
                        class: "textarea",
                        readonly: true,
                        value: "{content}"
                    }
                }
            }
        }
    }
}

#[component]
pub fn ProgressBar(percent: f64, color: Option<&'static str>) -> Element {
    let pct = percent.clamp(0.0, 100.0);
    let fill_color = color.unwrap_or(if pct > 85.0 {
        "#ef4444"
    } else if pct > 65.0 {
        "#f59e0b"
    } else {
        "#3b82f6"
    });
    rsx! {
        div { class: "progress-track",
            div {
                class: "progress-fill",
                style: "width: {pct:.1}%; background: {fill_color};"
            }
        }
    }
}

#[component]
pub fn TrafficChartSvg(history: VecDeque<TrafficPoint>) -> Element {
    let w = 340.0_f64;
    let h = 110.0_f64;
    let pad = 8.0_f64;

    let max_val = history
        .iter()
        .map(|p| p.up.max(p.down))
        .fold(1024.0_f64, f64::max);

    let build_points = |is_up: bool| -> String {
        if history.is_empty() {
            return String::new();
        }
        let n = history.len().max(2) as f64;
        history
            .iter()
            .enumerate()
            .map(|(i, p)| {
                let x = pad + (i as f64 / (n - 1.0)) * (w - pad * 2.0);
                let v = if is_up { p.up } else { p.down };
                let y = h - pad - (v / max_val) * (h - pad * 2.0);
                format!("{x:.1},{y:.1}")
            })
            .collect::<Vec<_>>()
            .join(" ")
    };

    let up_pts = build_points(true);
    let down_pts = build_points(false);

    rsx! {
        div { style: "width: 100%; overflow: hidden;",
            div { class: "row-between muted", style: "margin-bottom: 4px;",
                span { "峰值刻度: {format_speed(max_val)}" }
                span {
                    span { style: "color: #38bdf8; margin-right: 10px;", "● 下行" }
                    span { style: "color: #34d399;", "● 上行" }
                }
            }
            svg {
                view_box: "0 0 340 110",
                style: "width: 100%; height: 110px; background: #0b1120; border-radius: 10px; border: 1px solid #24324d;",
                line { x1: "0", y1: "55", x2: "340", y2: "55", stroke: "#1e293b", stroke_dasharray: "4 4" }
                if !down_pts.is_empty() {
                    polyline {
                        fill: "none",
                        stroke: "#38bdf8",
                        stroke_width: "2",
                        points: "{down_pts}"
                    }
                }
                if !up_pts.is_empty() {
                    polyline {
                        fill: "none",
                        stroke: "#34d399",
                        stroke_width: "2",
                        points: "{up_pts}"
                    }
                }
            }
        }
    }
}
