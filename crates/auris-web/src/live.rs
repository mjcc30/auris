//! Live channels to the UI: the state WebSocket (`/ws`) and the "Play here"
//! browser output (`/api/player/output`, PCM stream on `/ws/audio`).

use std::collections::HashMap;
use std::sync::Mutex;

use axum::{
    Json, Router,
    extract::{Query, State, WebSocketUpgrade},
    response::Response,
    routing::get,
};
use futures_util::{SinkExt, StreamExt};
use serde::Deserialize;

use auris_core::{AurisError, OutputMode, contain_async};

use crate::{ApiResult, AppState, state_feed::Feed};

pub(crate) fn router() -> Router<AppState> {
    Router::new()
        .route("/ws", get(ws_handler))
        .route("/ws/audio", get(ws_audio_handler))
}

// ---------- devices with an open UI (#668) ----------

/// UIs open on a device (`/ws` connections that sent an id) and the one
/// "Play here" targets; no target means every browser plays, as before.
#[derive(Default)]
pub struct LiveClients {
    /// id -> (display name, open connections: a reload overlaps two).
    open: Mutex<HashMap<String, (String, usize)>>,
    target: Mutex<Option<String>>,
}

impl LiveClients {
    fn join(&self, id: &str, name: &str) {
        let mut open = self.open.lock().unwrap_or_else(|e| e.into_inner());
        let e = open.entry(id.to_string()).or_insert((String::new(), 0));
        e.0 = name.to_string();
        e.1 += 1;
    }

    fn leave(&self, id: &str) {
        let mut open = self.open.lock().unwrap_or_else(|e| e.into_inner());
        if let Some(e) = open.get_mut(id) {
            e.1 -= 1;
            if e.1 == 0 {
                open.remove(id);
            }
        }
    }

    fn target(&self) -> Option<String> {
        self.target
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .clone()
    }

    fn set_target(&self, id: Option<String>) {
        *self.target.lock().unwrap_or_else(|e| e.into_inner()) = id;
    }

    /// Whether the browser `me` gets the PCM stream.
    fn plays(&self, me: Option<&str>) -> bool {
        match self.target() {
            None => true,
            Some(t) => me == Some(t.as_str()),
        }
    }
}

/// A device id is a plain token chosen by the page (1-64 of `[A-Za-z0-9_-]`).
fn valid_id(id: &str) -> bool {
    (1..=64).contains(&id.len())
        && id
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_')
}

/// Display name sent by the page, trimmed and bounded.
fn clean_name(name: Option<&str>) -> String {
    let n: String = name.unwrap_or("").trim().chars().take(60).collect();
    if n.is_empty() { "Navigateur".into() } else { n }
}

#[derive(Deserialize)]
pub(crate) struct ClientQuery {
    client: Option<String>,
    name: Option<String>,
    /// Asks `/ws` for the light form: number of the queue already held (#1023).
    queue_rev: Option<u64>,
}

/// `GET /api/player/clients`: devices with an open UI and the "Play here" target.
pub(crate) async fn get_clients(State(s): State<AppState>) -> Json<serde_json::Value> {
    let mut list: Vec<serde_json::Value> = s
        .live
        .open
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .iter()
        .map(|(id, (name, _))| serde_json::json!({ "id": id, "name": name }))
        .collect();
    list.sort_by(|a, b| a["name"].as_str().cmp(&b["name"].as_str()));
    Json(serde_json::json!({ "clients": list, "target": s.live.target() }))
}

// ---------- "Play here": browser output ----------

#[derive(Deserialize)]
pub(crate) struct OutputBody {
    mode: OutputMode,
    /// Browser that plays (#668); absent: every open browser, as before.
    client: Option<String>,
}

pub(crate) async fn post_output(
    State(s): State<AppState>,
    Json(b): Json<OutputBody>,
) -> ApiResult<Json<auris_core::PlayerState>> {
    if let Some(id) = b.client.as_deref().filter(|id| !valid_id(id)) {
        return Err(AurisError::other(format!("appareil invalide: {id}")).into());
    }
    s.live
        .set_target(b.client.filter(|_| b.mode == OutputMode::Browser));
    s.engine.set_output_mode(b.mode);
    let device = s.engine.state().audio_device;
    s.persist_player(device, b.mode);
    Ok(Json(s.engine.state()))
}

pub(crate) async fn ws_audio_handler(
    ws: WebSocketUpgrade,
    Query(q): Query<ClientQuery>,
    State(s): State<AppState>,
) -> Response {
    let me = q.client.filter(|id| valid_id(id));
    ws.on_upgrade(move |socket| async move {
        // a panic closes this connection only (#1129)
        let _ = contain_async(handle_ws_audio(socket, s, me)).await;
    })
}

/// "Play here" binary stream: 1st text frame = JSON spec, then PCM f32 LE,
/// sent only to the targeted browser when there is one (#668).
async fn handle_ws_audio(socket: axum::extract::ws::WebSocket, s: AppState, me: Option<String>) {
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
    let live = s.live.clone();
    let send = async move {
        loop {
            match frames.recv().await {
                Ok(auris_core::BrowserFrame::Spec { rate, channels }) => {
                    let m = serde_json::json!({ "type": "audio_spec", "sample_rate": rate, "channels": channels });
                    if tx.send(Message::Text(m.to_string().into())).await.is_err() {
                        break;
                    }
                }
                Ok(_) if !live.plays(me.as_deref()) => {}
                Ok(auris_core::BrowserFrame::Flush) => {
                    let m = r#"{"type":"audio_flush"}"#;
                    if tx.send(Message::Text(m.into())).await.is_err() {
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
    };
    let receive = async move {
        while let Some(msg) = rx.next().await {
            match msg {
                Ok(Message::Close(_)) => break,
                Ok(_) => {}
                Err(_) => break,
            }
        }
    };
    // one task for both: when one ends, the connection does
    tokio::select! {
        () = send => {}
        () = receive => {}
    }
}

// ---------- WebSocket ----------

pub(crate) async fn ws_handler(
    ws: WebSocketUpgrade,
    Query(q): Query<ClientQuery>,
    State(s): State<AppState>,
) -> Response {
    let device = q
        .client
        .filter(|id| valid_id(id))
        .map(|id| (id, clean_name(q.name.as_deref())));
    ws.on_upgrade(move |socket| async move {
        if let Some((id, name)) = &device {
            s.live.join(id, name);
        }
        // a panic closes this connection only (#1129)
        let _ = contain_async(handle_ws(socket, &s, q.queue_rev)).await;
        if let Some((id, _)) = &device {
            s.live.leave(id);
        }
    })
}

async fn handle_ws(socket: axum::extract::ws::WebSocket, s: &AppState, held: Option<u64>) {
    let (mut tx, mut rx) = socket.split();
    let mut events = s.engine.events.subscribe();
    // send the current state immediately
    let mut feed = Feed::new(s.engine.clone(), held);
    let initial = feed.hello();
    let _ = tx
        .send(axum::extract::ws::Message::Text(initial.into()))
        .await;
    let send = async move {
        loop {
            match events.recv().await {
                Ok(ev) => {
                    let Some(msg) = feed.message(&ev) else {
                        continue;
                    };
                    let msg = axum::extract::ws::Message::Text(msg.into());
                    if tx.send(msg).await.is_err() {
                        break;
                    }
                }
                Err(tokio::sync::broadcast::error::RecvError::Lagged(_)) => continue,
                Err(tokio::sync::broadcast::error::RecvError::Closed) => break,
            }
        }
    };
    // reads (ping/pong + closes); incoming commands are ignored for now
    let receive = async move {
        while let Some(msg) = rx.next().await {
            match msg {
                Ok(axum::extract::ws::Message::Close(_)) => break,
                Ok(_) => {}
                Err(_) => break,
            }
        }
    };
    // one task for both: when one ends, the connection does
    tokio::select! {
        () = send => {}
        () = receive => {}
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn device_id_is_a_bounded_plain_token_668() {
        assert!(valid_id("a1b2-C3_d4"));
        assert!(valid_id(&"x".repeat(64)));
        assert!(!valid_id(""));
        assert!(!valid_id(&"x".repeat(65)));
        assert!(!valid_id("tab a"));
        assert!(!valid_id("tab/a"));
    }

    #[test]
    fn device_name_trimmed_bounded_with_default_668() {
        assert_eq!(clean_name(Some("  iPad  ")), "iPad");
        assert_eq!(
            clean_name(Some("é".repeat(80).as_str())).chars().count(),
            60
        );
        assert_eq!(clean_name(Some("   ")), "Navigateur");
        assert_eq!(clean_name(None), "Navigateur");
    }

    #[test]
    fn target_plays_only_there_and_reloads_overlap_668() {
        let l = LiveClients::default();
        assert!(l.plays(None) && l.plays(Some("a")));
        l.set_target(Some("a".into()));
        assert!(l.plays(Some("a")));
        assert!(!l.plays(Some("b")) && !l.plays(None));
        // a reload opens the new socket before the old one closes
        l.join("a", "iPad");
        l.join("a", "iPad");
        l.leave("a");
        assert!(l.open.lock().unwrap().contains_key("a"));
        l.leave("a");
        assert!(l.open.lock().unwrap().is_empty());
        l.leave("unknown");
    }
}
