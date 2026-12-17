//! Live channels to the UI: the state WebSocket (`/ws`) and the "Play here"
//! browser output (`/api/player/output`, PCM stream on `/ws/audio`).

use axum::{
    Json,
    extract::{State, WebSocketUpgrade},
    response::Response,
};
use futures_util::{SinkExt, StreamExt};
use serde::Deserialize;

use auris_core::OutputMode;

use crate::{AppState, WsEvent};

// ---------- "Play here": browser output ----------

#[derive(Deserialize)]
pub(crate) struct OutputBody {
    mode: OutputMode,
}

pub(crate) async fn post_output(
    State(s): State<AppState>,
    Json(b): Json<OutputBody>,
) -> Json<auris_core::PlayerState> {
    s.engine.set_output_mode(b.mode);
    let device = s.engine.state().audio_device;
    s.persist_player(device, b.mode);
    Json(s.engine.state())
}

pub(crate) async fn ws_audio_handler(ws: WebSocketUpgrade, State(s): State<AppState>) -> Response {
    ws.on_upgrade(move |socket| handle_ws_audio(socket, s))
}

/// "Play here" binary stream: 1st text frame = JSON spec, then PCM f32 LE.
async fn handle_ws_audio(socket: axum::extract::ws::WebSocket, s: AppState) {
    use axum::extract::ws::Message;
    let (mut tx, mut rx) = socket.split();
    let mut frames = s.engine.browser_tx.subscribe();
    // current state on connect
    let st = s.engine.state();
    let hello = serde_json::json!({
        "type": "audio_mode",
        "mode": st.output_mode,
        "status": st.status,
    });
    let _ = tx.send(Message::Text(hello.to_string().into())).await;
    if let Some((rate, channels)) = s.engine.browser_spec() {
        let spec =
            serde_json::json!({ "type": "audio_spec", "sample_rate": rate, "channels": channels });
        let _ = tx.send(Message::Text(spec.to_string().into())).await;
    }
    let send_task = tokio::spawn(async move {
        loop {
            match frames.recv().await {
                Ok(auris_core::BrowserFrame::Spec { rate, channels }) => {
                    let m = serde_json::json!({ "type": "audio_spec", "sample_rate": rate, "channels": channels });
                    if tx.send(Message::Text(m.to_string().into())).await.is_err() {
                        break;
                    }
                }
                Ok(auris_core::BrowserFrame::Pcm(samples)) => {
                    let mut bytes = Vec::with_capacity(samples.len() * 4);
                    for s in samples.iter() {
                        bytes.extend_from_slice(&s.to_le_bytes());
                    }
                    if tx.send(Message::Binary(bytes.into())).await.is_err() {
                        break;
                    }
                }
                Err(tokio::sync::broadcast::error::RecvError::Lagged(n)) => {
                    let m = serde_json::json!({ "type": "audio_lag", "skipped": n });
                    let _ = tx.send(Message::Text(m.to_string().into())).await;
                }
                Err(tokio::sync::broadcast::error::RecvError::Closed) => break,
            }
        }
    });
    while let Some(msg) = rx.next().await {
        match msg {
            Ok(Message::Close(_)) => break,
            Ok(_) => {}
            Err(_) => break,
        }
    }
    send_task.abort();
}

// ---------- WebSocket ----------

pub(crate) async fn ws_handler(ws: WebSocketUpgrade, State(s): State<AppState>) -> Response {
    ws.on_upgrade(move |socket| handle_ws(socket, s))
}

async fn handle_ws(socket: axum::extract::ws::WebSocket, s: AppState) {
    let (mut tx, mut rx) = socket.split();
    let mut events = s.engine.events.subscribe();
    // send the current state immediately
    let initial = WsEvent::state(&s.engine.state());
    let _ = tx
        .send(axum::extract::ws::Message::Text(
            serde_json::to_string(&initial).unwrap_or_default().into(),
        ))
        .await;
    let send_task = tokio::spawn(async move {
        loop {
            match events.recv().await {
                Ok(ev) => {
                    let msg = axum::extract::ws::Message::Text(
                        serde_json::to_string(&ev).unwrap_or_default().into(),
                    );
                    if tx.send(msg).await.is_err() {
                        break;
                    }
                }
                Err(tokio::sync::broadcast::error::RecvError::Lagged(_)) => continue,
                Err(tokio::sync::broadcast::error::RecvError::Closed) => break,
            }
        }
    });
    // reads (ping/pong + closes); incoming commands are ignored for now
    while let Some(msg) = rx.next().await {
        match msg {
            Ok(axum::extract::ws::Message::Close(_)) => break,
            Ok(_) => {}
            Err(_) => break,
        }
    }
    send_task.abort();
}
