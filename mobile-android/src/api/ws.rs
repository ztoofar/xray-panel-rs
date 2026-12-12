use futures_util::StreamExt;
use tokio::sync::watch;
use tokio_tungstenite::tungstenite::{client::IntoClientRequest, http::HeaderValue, Message};

use crate::api::types::{TrafficWsPayload, WsFrame};
use crate::api::LumenApiClient;

/// 后台维持 `/ws` WebSocket 实时速率连接，断开后自动重连
pub async fn run_traffic_ws(
    client: LumenApiClient,
    mut stop_rx: watch::Receiver<bool>,
    mut on_payload: impl FnMut(TrafficWsPayload),
) {
    loop {
        if *stop_rx.borrow() {
            break;
        }
        let Some(sess) = client.current_session() else {
            tokio::time::sleep(std::time::Duration::from_secs(2)).await;
            continue;
        };

        let ws_url = client.ws_url();
        let req_res = ws_url.into_client_request();
        let Ok(mut req) = req_res else {
            tokio::time::sleep(std::time::Duration::from_secs(5)).await;
            continue;
        };

        if let Ok(val) = HeaderValue::from_str(&format!("xpanel_session={}", sess.session_cookie)) {
            req.headers_mut().insert("Cookie", val);
        }

        match tokio_tungstenite::connect_async(req).await {
            Ok((mut stream, _)) => {
                loop {
                    tokio::select! {
                        _ = stop_rx.changed() => {
                            if *stop_rx.borrow() {
                                return;
                            }
                        }
                        msg = stream.next() => {
                            match msg {
                                Some(Ok(Message::Text(text))) => {
                                    if let Ok(frame) = serde_json::from_str::<WsFrame>(&text) {
                                        if frame.msg_type == "traffic" {
                                            on_payload(frame.payload);
                                        }
                                    }
                                }
                                Some(Ok(Message::Close(_))) | None => break,
                                Some(Err(_)) => break,
                                _ => {}
                            }
                        }
                    }
                }
            }
            Err(_) => {
                // 等待后重试
            }
        }

        tokio::select! {
            _ = stop_rx.changed() => {
                if *stop_rx.borrow() {
                    return;
                }
            }
            _ = tokio::time::sleep(std::time::Duration::from_secs(4)) => {}
        }
    }
}
