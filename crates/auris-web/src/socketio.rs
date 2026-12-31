//! socket.io 2.x compatibility (Engine.IO v3, EIO=3) — #45.
//!
//! Allows existing Volumio mobile clients to drive Auris:
//! handshake polling `GET /socket.io/?EIO=3&transport=polling`, long-poll,
//! POST of packets, websocket upgrade, then the socket.io layer (packets `4x`)
//! with the usual Volumio events (`play`, `pause`, `setVolume`, …) and the
//! `pushState` / `pushQueue` pushes.
//!
//! In EIO=3 the **client** pings ("2") and the server answers
//! pong ("3"). Polling packets are prefixed `len:` and separated by \x1e.

use std::collections::HashMap;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};

use axum::{
    Router,
    body::Bytes,
    extract::{FromRequestParts, Query, State},
    http::{StatusCode, header},
    response::{IntoResponse, Response},
    routing::get,
};

type Request = axum::extract::Request;
use tokio::sync::mpsc;

use auris_core::{MutexExt, RepeatMode, contain_async};
use auris_player::PlayerEngine;

use crate::{AppState, contain::OnDrop};

mod payload;
use payload::{decode_payload, encode_payload};

pub(crate) fn router() -> Router<AppState> {
    Router::new().route("/socket.io/", get(socketio_get).post(socketio_post))
}

/// `pushState` or `pushQueue` of a session. One at most waits, and its text is
/// made when it leaves: a client that does not read must not pile up whole
/// queues (#1023).
struct Push {
    name: &'static str,
    waiting: AtomicBool,
}

impl Push {
    fn new(name: &'static str) -> Arc<Self> {
        let waiting = AtomicBool::new(false);
        Arc::new(Push { name, waiting })
    }
}

enum Packet {
    Text(String),
    Push(Arc<Push>),
}

impl Packet {
    fn text(self, engine: &PlayerEngine) -> String {
        let push = match self {
            Packet::Text(t) => return t,
            Packet::Push(p) => p,
        };
        // before the read: a change that comes next pushes again
        push.waiting.store(false, Ordering::SeqCst);
        let st = engine.state();
        let json = if push.name == "pushQueue" {
            serde_json::to_string(&(push.name, st.queue))
        } else {
            serde_json::to_string(&(push.name, st))
        };
        format!("42{}", json.unwrap_or_default())
    }
}

struct Session {
    tx: mpsc::Sender<Packet>,
    /// Receiver of outgoing packets, "borrowed" for the duration of a long-poll.
    rx: Mutex<Option<mpsc::Receiver<Packet>>>,
    state: Arc<Push>,
    queue: Arc<Push>,
}

impl Session {
    fn push(&self, p: &Arc<Push>) {
        if !p.waiting.swap(true, Ordering::SeqCst)
            && self.tx.try_send(Packet::Push(p.clone())).is_err()
        {
            p.waiting.store(false, Ordering::SeqCst);
        }
    }
}

/// Engine.IO session hub (#45).
#[derive(Default)]
pub struct SocketIoHub {
    sessions: Mutex<HashMap<String, Session>>,
}

impl SocketIoHub {
    pub fn new() -> Arc<Self> {
        Arc::new(SocketIoHub::default())
    }

    /// Opens a session; returns the sid.
    pub fn open(&self) -> String {
        let sid = format!("{:016x}{:016x}", rand_u64(), rand_u64());
        let (tx, rx) = mpsc::channel(256);
        self.sessions.lock_or_recover().insert(
            sid.clone(),
            Session {
                tx,
                rx: Mutex::new(Some(rx)),
                state: Push::new("pushState"),
                queue: Push::new("pushQueue"),
            },
        );
        sid
    }

    pub fn close(&self, sid: &str) {
        self.sessions.lock_or_recover().remove(sid);
    }

    /// Sends a raw EIO packet to a session (noop if the session is closed).
    pub fn send(&self, sid: &str, packet: &str) {
        if let Some(sess) = self.sessions.lock_or_recover().get(sid) {
            let _ = sess.tx.try_send(Packet::Text(packet.to_string()));
        }
    }

    /// Broadcasts a packet to all sessions (extraction progress).
    pub fn broadcast(&self, packet: &str) {
        for sess in self.sessions.lock_or_recover().values() {
            let _ = sess.tx.try_send(Packet::Text(packet.to_string()));
        }
    }

    /// `pushState` to every session, on each engine event.
    pub(crate) fn broadcast_state(&self) {
        for sess in self.sessions.lock_or_recover().values() {
            sess.push(&sess.state);
        }
    }

    fn push_state(&self, sid: &str) {
        if let Some(sess) = self.sessions.lock_or_recover().get(sid) {
            sess.push(&sess.state);
        }
    }

    fn push_queue(&self, sid: &str) {
        if let Some(sess) = self.sessions.lock_or_recover().get(sid) {
            sess.push(&sess.queue);
        }
    }

    pub fn session_count(&self) -> usize {
        self.sessions.lock_or_recover().len()
    }

    /// Borrows a session's receiver for a long-poll, restores it afterwards.
    async fn poll(&self, sid: &str, wait: std::time::Duration) -> Vec<Packet> {
        let rx = self
            .sessions
            .lock_or_recover()
            .get(sid)
            .and_then(|s| s.rx.lock_or_recover().take());
        let Some(mut rx) = rx else {
            return vec![Packet::Text("6".into())]; // noop
        };
        let mut packets = Vec::new();
        if let Ok(Some(p)) = tokio::time::timeout(wait, rx.recv()).await {
            packets.push(p);
        }
        while let Ok(p) = rx.try_recv() {
            packets.push(p);
        }
        if let Some(sess) = self.sessions.lock_or_recover().get(sid) {
            *sess.rx.lock_or_recover() = Some(rx);
        }
        if packets.is_empty() {
            packets.push(Packet::Text("6".into())); // noop
        }
        packets
    }
}

fn rand_u64() -> u64 {
    use std::time::{SystemTime, UNIX_EPOCH};
    let n = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_nanos() as u64)
        .unwrap_or(0x9E3779B97F4A7C15);
    let mut x = n | 1;
    x ^= x << 13;
    x ^= x >> 7;
    x ^= x << 17;
    x
}

const PING_INTERVAL_MS: u64 = 25000;
const PING_TIMEOUT_MS: u64 = 60000;

/// Single GET /socket.io/ entry point: websocket if upgrade requested, else polling.
pub async fn socketio_get(State(s): State<AppState>, req: Request) -> Response {
    let (mut parts, _body) = req.into_parts();
    let q = match Query::<HashMap<String, String>>::from_request_parts(&mut parts, &s).await {
        Ok(q) => q.0,
        Err(e) => return e.into_response(),
    };
    let wants_ws = parts
        .headers
        .get(header::UPGRADE)
        .map(|v| v.as_bytes().eq_ignore_ascii_case(b"websocket"))
        .unwrap_or(false);
    if wants_ws && q.get("transport").map(|t| t.as_str()) == Some("websocket") {
        match axum::extract::ws::WebSocketUpgrade::from_request_parts(&mut parts, &s).await {
            Ok(ws) => {
                let state = s.clone();
                return ws
                    .on_upgrade(move |socket| async move {
                        // a panic closes this connection only (#1129)
                        let _ = contain_async(ws_session(socket, state, q)).await;
                    })
                    .into_response();
            }
            Err(e) => return e.into_response(),
        }
    }
    // polling
    match q.get("sid") {
        None => {
            // handshake
            let sid = s.socketio.open();
            let open = serde_json::json!({
                "sid": sid,
                "upgrades": ["websocket"],
                "pingInterval": PING_INTERVAL_MS,
                "pingTimeout": PING_TIMEOUT_MS,
            });
            // socket.io 2.x: the server proactively connects the '/' namespace
            s.socketio
                .send(&sid, &format!("40{}", serde_json::json!({ "sid": sid })));
            s.socketio.push_state(&sid);
            s.socketio.push_queue(&sid);
            payload_response(vec![format!("0{}", open)])
        }
        Some(sid) => {
            let packets = s
                .socketio
                .poll(sid, std::time::Duration::from_millis(PING_INTERVAL_MS))
                .await;
            payload_response(packets.into_iter().map(|p| p.text(&s.engine)).collect())
        }
    }
}

fn payload_response(packets: Vec<String>) -> Response {
    (
        StatusCode::OK,
        [(header::CONTENT_TYPE, "text/plain; charset=UTF-8")],
        encode_payload(&packets),
    )
        .into_response()
}

/// POST polling: incoming packets from the client.
pub async fn socketio_post(
    State(s): State<AppState>,
    Query(q): Query<HashMap<String, String>>,
    body: Bytes,
) -> Response {
    let sid = q.get("sid").cloned().unwrap_or_default();
    let text = String::from_utf8_lossy(&body);
    for packet in decode_payload(&text) {
        handle_eio_packet(&s, &sid, &packet);
    }
    (StatusCode::OK, [(header::CONTENT_TYPE, "text/plain")], "ok").into_response()
}

/// Handles a raw incoming EIO packet (polling or ws).
fn handle_eio_packet(s: &AppState, sid: &str, packet: &str) {
    // empty, or starts with a character of several bytes: not a packet
    let Some((kind, rest)) = packet.split_at_checked(1) else {
        return;
    };
    match kind {
        "2" => s.socketio.send(sid, "3"), // ping client -> pong
        "4" => handle_sio_packet(s, sid, rest),
        "1" => s.socketio.close(sid),
        _ => {}
    }
}

/// socket.io packet (after the EIO "4"): 0 connect, 1 disconnect, 2 event.
fn handle_sio_packet(s: &AppState, sid: &str, packet: &str) {
    let Some((t, rest)) = packet.split_at_checked(1) else {
        return;
    };
    match t {
        "0" => {
            s.socketio
                .send(sid, &format!("40{}", serde_json::json!({ "sid": sid })));
            s.socketio.push_state(sid);
            s.socketio.push_queue(sid);
        }
        "1" => s.socketio.close(sid),
        "2" => {
            if let Ok(arr) = serde_json::from_str::<Vec<serde_json::Value>>(rest)
                && let Some(name) = arr.first().and_then(|v| v.as_str())
            {
                dispatch(s, sid, name, &arr[1..]);
            }
        }
        _ => {}
    }
}

/// Volumio-style socket.io commands (v1.7) -> engine.
fn dispatch(s: &AppState, sid: &str, name: &str, args: &[serde_json::Value]) {
    let e = &s.engine;
    match name {
        "getState" => s.socketio.push_state(sid),
        "getQueue" => s.socketio.push_queue(sid),
        "play" => {
            if let Some(uri) = args
                .first()
                .and_then(|a| a.get("uri").and_then(|u| u.as_str()))
            {
                e.play_uri(uri.to_string());
            } else if let Some(idx) = args.first().and_then(|a| a.as_u64()) {
                e.play_queue_index(idx as usize);
            } else {
                e.resume();
            }
        }
        "pause" => e.pause(),
        "resume" => e.resume(),
        "stop" => e.stop(),
        "next" | "nexttrack" => e.next(),
        "previous" | "previoustrack" => e.prev(),
        "seek" => {
            if let Some(v) = args.first().and_then(|a| a.as_f64()) {
                let secs = if v > 10000.0 { v / 1000.0 } else { v }; // tolerates ms
                e.seek(secs);
            }
        }
        "setVolume" | "volume" => {
            if let Some(v) = args.first().and_then(|a| a.as_f64()) {
                e.set_volume(v.clamp(0.0, 100.0) as u8);
            }
        }
        "mute" => e.set_muted(args.first().and_then(|a| a.as_bool()).unwrap_or(true)),
        "unmute" => e.set_muted(false),
        "repeat" => {
            let mode = match args.first().and_then(|a| a.as_str()).unwrap_or("") {
                "all" | "true" | "1" => RepeatMode::All,
                "one" => RepeatMode::One,
                _ => RepeatMode::Off,
            };
            e.set_repeat(mode);
        }
        "shuffle" => e.set_shuffle(args.first().and_then(|a| a.as_bool()).unwrap_or(false)),
        "clearQueue" => e.clear_queue(),
        "playQueueIndex" => {
            if let Some(i) = args.first().and_then(|a| a.as_u64()) {
                e.play_queue_index(i as usize);
            }
        }
        "removeFromQueue" => {
            if let Some(i) = args.first().and_then(|a| a.as_u64()) {
                e.remove_queue_item(i as usize);
            }
        }
        "addToQueue" => {
            if let Some(uri) = args
                .first()
                .and_then(|a| a.get("uri").and_then(|u| u.as_str()))
                && let Some(t) = s.library.get_by_uri(uri)
            {
                e.enqueue(t);
            }
        }
        _ => tracing::debug!("socket.io: événement ignoré: {name}"),
    }
}

/// Engine.IO websocket session: raw packets per frame.
async fn ws_session(socket: axum::extract::ws::WebSocket, s: AppState, q: HashMap<String, String>) {
    use futures_util::{SinkExt, StreamExt};
    let (mut tx, mut rx) = socket.split();
    // polling->ws upgrade: the client provides its existing sid
    let sid = match q.get("sid") {
        Some(existing) if !existing.is_empty() => existing.clone(),
        _ => s.socketio.open(),
    };
    let open = serde_json::json!({
        "sid": sid,
        "upgrades": [],
        "pingInterval": PING_INTERVAL_MS,
        "pingTimeout": PING_TIMEOUT_MS,
    });
    if tx
        .send(axum::extract::ws::Message::Text(
            format!("0{}", open).into(),
        ))
        .await
        .is_err()
    {
        return;
    }
    // socket.io connect + current state
    s.socketio
        .send(&sid, &format!("40{}", serde_json::json!({ "sid": sid })));
    s.socketio.push_state(&sid);
    s.socketio.push_queue(&sid);

    // pumps the session's outgoing packets to the ws
    let out = {
        let mut sessions = s.socketio.sessions.lock_or_recover();
        match sessions.get_mut(&sid) {
            Some(sess) => sess.rx.lock_or_recover().take(),
            None => None,
        }
    };
    let Some(mut out_rx) = out else {
        return;
    };
    let _closed = OnDrop(|| s.socketio.close(&sid));
    let send = async {
        while let Some(p) = out_rx.recv().await {
            if tx
                .send(axum::extract::ws::Message::Text(p.text(&s.engine).into()))
                .await
                .is_err()
            {
                break;
            }
        }
    };
    let receive = async {
        while let Some(msg) = rx.next().await {
            match msg {
                Ok(axum::extract::ws::Message::Text(t)) => {
                    for packet in t.split('\x1e') {
                        handle_eio_packet(&s, &sid, packet);
                    }
                }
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
    fn hub_open_send_close() {
        let hub = SocketIoHub::default();
        let sid = hub.open();
        assert_eq!(hub.session_count(), 1);
        hub.send(&sid, "3");
        hub.broadcast("42[]");
        // one state waits at most, whatever the number of events (#1023)
        for _ in 0..300 {
            hub.broadcast_state();
        }
        let waiting = hub.sessions.lock().unwrap()[&sid].tx.clone();
        assert_eq!(waiting.max_capacity() - waiting.capacity(), 3);
        hub.close(&sid);
        assert_eq!(hub.session_count(), 0);
    }
}
