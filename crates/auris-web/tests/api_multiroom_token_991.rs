//! Multiroom between two Auris that have an access token (#991): the same
//! token joins them, it is never sent, and what goes through cannot be used
//! for anything else.

use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex};

use auris_library::Library;
use auris_player::PlayerEngine;
use auris_sources::SourcesManager;
use auris_updater::{Updater, UpdaterConfig};
use auris_web::{AppState, router};
use axum::{Router, body::Bytes, extract::State, http::HeaderMap, http::Method, http::Uri};
use reqwest::StatusCode;
use serde_json::{Value, json};

const TOKEN: &str = "owner-token-991";
const RECEIVE: &str = "/api/multiroom/receive";

async fn listen(app: Router) -> String {
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    tokio::spawn(async move { axum::serve(listener, app).await.unwrap() });
    format!("http://{addr}")
}

async fn auris(token: Option<&str>) -> (String, AppState) {
    static SEQ: AtomicU64 = AtomicU64::new(0);
    let n = SEQ.fetch_add(1, Ordering::Relaxed);
    let root = std::env::temp_dir().join(format!("auris-mr991-{}-{n}", std::process::id()));
    let _ = std::fs::remove_dir_all(&root);
    std::fs::create_dir_all(&root).unwrap();
    let sources = Arc::new(SourcesManager::new(vec![]).unwrap());
    let library = Arc::new(Library::open(&root.join("db"), sources.clone()).unwrap());
    let engine = PlayerEngine::start(sources.clone(), None, 80, false);
    let updater = Arc::new(Updater::new(UpdaterConfig {
        current_version: "0.1.0".into(),
        auto_check: false,
        ..Default::default()
    }));
    let state = AppState::new(engine, library, sources, updater, root);
    state.settings.write().unwrap().system.access_token = token.map(str::to_string);
    (listen(router(state.clone())).await, state)
}

/// One request as the network saw it.
#[derive(Clone)]
struct Seen {
    path: String,
    headers: HeaderMap,
    body: Bytes,
}

impl Seen {
    fn proof(&self) -> Option<&str> {
        self.headers.get("authorization")?.to_str().ok()
    }
}

/// The network between two Auris: writes everything down, and can keep a
/// request that carries a proof instead of delivering it.
#[derive(Clone)]
struct Wire {
    to: String,
    seen: Arc<Mutex<Vec<Seen>>>,
    keep: Arc<AtomicBool>,
}

impl Wire {
    fn kept_command(&self) -> Seen {
        let seen = self.seen.lock().unwrap();
        seen.iter()
            .rfind(|s| s.path == RECEIVE && s.proof().is_some())
            .cloned()
            .expect("a signed command")
    }
}

async fn relay(
    State(wire): State<Wire>,
    method: Method,
    uri: Uri,
    headers: HeaderMap,
    body: Bytes,
) -> (StatusCode, HeaderMap, Bytes) {
    let seen = Seen {
        path: uri.path().into(),
        headers: headers.clone(),
        body: body.clone(),
    };
    let keep = wire.keep.load(Ordering::Relaxed) && seen.proof().is_some();
    wire.seen.lock().unwrap().push(seen);
    if keep {
        return (
            StatusCode::SERVICE_UNAVAILABLE,
            HeaderMap::new(),
            Bytes::new(),
        );
    }
    let answer = reqwest::Client::new()
        .request(method, format!("{}{uri}", wire.to))
        .headers(headers)
        .body(body)
        .send()
        .await
        .unwrap();
    let (status, mut headers) = (answer.status(), answer.headers().clone());
    headers.remove("transfer-encoding");
    (status, headers, answer.bytes().await.unwrap())
}

struct Pair {
    leader: String,
    leader_state: AppState,
    member: String,
    member_state: AppState,
    group: String,
    wire: Wire,
}

/// A leader and a member of its group, as if the member had announced itself.
async fn pair(leader_token: Option<&str>, member_token: Option<&str>) -> Pair {
    let (leader, leader_state) = auris(leader_token).await;
    let (member, member_state) = auris(member_token).await;
    let wire = Wire {
        to: member.clone(),
        seen: Arc::default(),
        keep: Arc::default(),
    };
    let base = listen(Router::new().fallback(relay).with_state(wire.clone())).await;
    let id = member_state.multiroom.self_id.clone();
    let group = join(&leader_state, &id, &base);
    Pair {
        leader,
        leader_state,
        member,
        member_state,
        group,
        wire,
    }
}

fn join(leader: &AppState, id: &str, base: &str) -> String {
    let peer = json!({ "id": id, "name": "Kitchen", "base": base, "version": "0", "ts_ms": 0 });
    leader
        .multiroom
        .upsert_peer(serde_json::from_value(peer).unwrap());
    let group = leader.multiroom.create_group("home").id;
    leader.multiroom.set_member(&group, id, true).unwrap();
    group
}

/// What the page of the leader does, and the report it shows.
async fn group_volume(leader: &str, group: &str, volume: u8) -> Value {
    let answer = reqwest::Client::new()
        .post(format!("{leader}/api/multiroom/volume"))
        .bearer_auth(TOKEN)
        .json(&json!({ "group": group, "volume": volume }))
        .send()
        .await
        .unwrap();
    assert_eq!(answer.status(), 200);
    answer.json().await.unwrap()
}

/// Sends what the network saw to `url`, with another body when there is one.
async fn send(url: &str, seen: &Seen, body: Option<&'static str>) -> StatusCode {
    reqwest::Client::new()
        .post(url)
        .header("content-type", "application/json")
        .header("authorization", seen.proof().unwrap())
        .body(body.map_or(seen.body.clone(), Bytes::from))
        .send()
        .await
        .unwrap()
        .status()
}

#[tokio::test]
async fn the_same_token_joins_two_auris_and_is_never_sent_991() {
    let p = pair(Some(TOKEN), Some(TOKEN)).await;
    let report = group_volume(&p.leader, &p.group, 37).await;
    assert_eq!(report["ok"], json!(["local", "Kitchen"]), "{report}");
    assert_eq!(p.member_state.engine.state().volume, 37);
    let clock = p
        .leader_state
        .multiroom
        .peer_clock(&p.member_state.multiroom.self_id);
    assert!(clock.is_some(), "the clock of the member was measured");
    for s in p.wire.seen.lock().unwrap().iter() {
        let sent = format!(
            "{} {:?} {}",
            s.path,
            s.headers,
            String::from_utf8_lossy(&s.body)
        );
        assert!(!sent.contains(TOKEN), "token sent: {sent}");
    }
}

#[tokio::test]
async fn a_signed_command_works_once_as_it_is_and_nowhere_else_991() {
    let p = pair(Some(TOKEN), Some(TOKEN)).await;
    p.wire.keep.store(true, Ordering::Relaxed);
    group_volume(&p.leader, &p.group, 37).await;
    let command = p.wire.kept_command();
    let at_member = format!("{}{RECEIVE}", p.member);

    let changed = Some(r#"{"action":"volume","volume":100}"#);
    assert_eq!(send(&at_member, &command, changed).await, 401, "changed");
    let (other, other_state) = auris(Some(TOKEN)).await;
    let at_other = format!("{other}{RECEIVE}");
    assert_eq!(send(&at_other, &command, None).await, 401, "other device");
    for route in ["/api/player/pause", "/api/spotify/event"] {
        let url = format!("{}{route}", p.member);
        assert_eq!(send(&url, &command, None).await, 401, "{route}");
    }
    assert_eq!(other_state.engine.state().volume, 80);
    assert_eq!(p.member_state.engine.state().volume, 80);

    assert_eq!(send(&at_member, &command, None).await, 200, "as it is");
    assert_eq!(p.member_state.engine.state().volume, 37);
    p.member_state.engine.set_volume(50);
    assert_eq!(send(&at_member, &command, None).await, 401, "replayed");
    assert_eq!(p.member_state.engine.state().volume, 50);
}

#[tokio::test]
async fn different_tokens_are_refused_with_the_reason_991() {
    let p = pair(Some(TOKEN), Some("another-token")).await;
    let report = group_volume(&p.leader, &p.group, 37).await;
    assert_eq!(report["ok"], json!(["local"]));
    let why = report["failed"][0].as_str().unwrap();
    assert!(why.starts_with("Kitchen ("), "{why}");
    assert!(why.contains("different access token"), "{why}");
    assert_eq!(p.member_state.engine.state().volume, 80);
}

#[tokio::test]
async fn a_token_on_one_side_only_991() {
    // the member has none: an older version works the same, nothing is signed
    let p = pair(Some(TOKEN), None).await;
    let report = group_volume(&p.leader, &p.group, 37).await;
    assert_eq!(report["ok"], json!(["local", "Kitchen"]));
    assert_eq!(p.member_state.engine.state().volume, 37);
    let signed = |s: &Seen| s.proof().is_some();
    assert!(!p.wire.seen.lock().unwrap().iter().any(signed));

    // the leader has none
    let p = pair(None, Some(TOKEN)).await;
    let report = group_volume(&p.leader, &p.group, 37).await;
    let why = report["failed"][0].as_str().unwrap();
    assert!(why.contains("set the same access token"), "{why}");
    assert_eq!(p.member_state.engine.state().volume, 80);
}

#[tokio::test]
async fn no_token_anywhere_still_joins_991() {
    let p = pair(None, None).await;
    let report = group_volume(&p.leader, &p.group, 37).await;
    assert_eq!(report["ok"], json!(["local", "Kitchen"]));
    assert_eq!(p.member_state.engine.state().volume, 37);
}

/// A stalled network loses one probe of the clock, not the ones that worked:
/// without a clock, the member would play at once instead of with the others.
#[tokio::test]
async fn one_good_clock_probe_is_enough_991() {
    for good in 0..3 {
        let asked = Arc::new(AtomicU64::new(0));
        let clock = move || async move {
            if asked.fetch_add(1, Ordering::Relaxed) == good {
                Ok(axum::Json(json!({ "now_ms": 0 })))
            } else {
                Err(StatusCode::INTERNAL_SERVER_ERROR)
            }
        };
        let member = Router::new()
            .route("/api/multiroom/clock", axum::routing::get(clock))
            .route(RECEIVE, axum::routing::post(|| async {}));
        let base = listen(member).await;
        let (leader, leader_state) = auris(None).await;
        let group = join(&leader_state, "stalled", &base);
        let report = group_volume(&leader, &group, 37).await;
        assert_eq!(report["ok"], json!(["local", "Kitchen"]), "{report}");
        let clock = leader_state.multiroom.peer_clock("stalled");
        assert!(clock.is_some(), "only probe {good} worked");
    }
}

#[tokio::test]
async fn an_older_member_with_a_token_is_named_as_such_991() {
    let refuse = || async { StatusCode::UNAUTHORIZED };
    let base = listen(Router::new().fallback(refuse)).await;
    let (leader, leader_state) = auris(Some(TOKEN)).await;
    let group = join(&leader_state, "old", &base);
    let report = group_volume(&leader, &group, 37).await;
    let why = report["failed"][0].as_str().unwrap();
    assert!(why.contains("update Auris"), "{why}");
}

#[tokio::test]
async fn without_a_proof_the_internal_routes_stay_closed_991() {
    let (base, state) = auris(Some(TOKEN)).await;
    let http = reqwest::Client::new();
    for proof in ["", "Auris-Peer", "Auris-Peer x y", "Auris-Peer 0-0-0 0"] {
        let command = http
            .post(format!("{base}{RECEIVE}"))
            .header("authorization", proof)
            .json(&json!({ "action": "volume", "volume": 1 }));
        assert_eq!(command.send().await.unwrap().status(), 401, "{proof}");
        let clock = http
            .get(format!("{base}/api/multiroom/clock"))
            .header("authorization", proof);
        assert_eq!(clock.send().await.unwrap().status(), 401, "{proof}");
    }
    assert_eq!(state.engine.state().volume, 80);
}
