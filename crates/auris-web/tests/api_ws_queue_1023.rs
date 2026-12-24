//! What `/ws` and `/api/state` send of the queue (#1023): everything to an
//! ordinary client, as before; to a client that asks for the light form with
//! `queue_rev`, the queue only when it is not the one the client holds.

use std::sync::Arc;
use std::time::Duration;

use auris_core::Track;
use auris_library::Library;
use auris_player::PlayerEngine;
use auris_sources::SourcesManager;
use auris_updater::{Updater, UpdaterConfig};
use auris_web::{AppState, router};
use futures_util::StreamExt;
use serde_json::Value;
use tokio_tungstenite::tungstenite::Message;

type Ws =
    tokio_tungstenite::WebSocketStream<tokio_tungstenite::MaybeTlsStream<tokio::net::TcpStream>>;

struct Fixture {
    addr: String,
    engine: Arc<PlayerEngine>,
    root: std::path::PathBuf,
}

impl Drop for Fixture {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.root);
    }
}

fn track(i: usize) -> Track {
    Track::new(format!("src://gen/{i:04}.flac"), "gen".into())
}

/// A stopped player with `n` tracks in its queue.
async fn spawn(tag: &str, n: usize) -> Fixture {
    let root = std::env::temp_dir().join(format!("auris-1023-{tag}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&root);
    std::fs::create_dir_all(&root).unwrap();
    let sources = Arc::new(SourcesManager::new(vec![]).unwrap());
    let library = Arc::new(Library::open(&root, sources.clone()).unwrap());
    let engine = PlayerEngine::start(sources.clone(), None, 80, false);
    engine.enqueue_next((0..n).map(track).collect());
    let updater = Arc::new(Updater::new(UpdaterConfig {
        repo_owner: "mjcc30".into(),
        repo_name: "auris".into(),
        bin_name: "auris".into(),
        current_version: "0.1.0".into(),
        auto_check: false,
        ..Default::default()
    }));
    let state = AppState::new(engine.clone(), library, sources, updater, root.clone());
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap().to_string();
    tokio::spawn(async move { axum::serve(listener, router(state)).await.unwrap() });
    Fixture { addr, engine, root }
}

async fn connect(f: &Fixture, query: &str) -> Ws {
    let url = format!("ws://{}/ws{query}", f.addr);
    tokio_tungstenite::connect_async(url).await.unwrap().0
}

/// Next message, or `None` when nothing comes for a while.
async fn next(ws: &mut Ws) -> Option<Value> {
    match tokio::time::timeout(Duration::from_millis(700), ws.next()).await {
        Ok(Some(Ok(Message::Text(t)))) => Some(serde_json::from_str(&t).unwrap()),
        _ => None,
    }
}

async fn rest(f: &Fixture, held: Option<u64>) -> reqwest::Response {
    let mut r = reqwest::Client::new().get(format!("http://{}/api/state", f.addr));
    if let Some(rev) = held {
        r = r.header("x-queue-rev", rev);
    }
    r.send().await.unwrap()
}

fn uris(queue: &Value) -> Vec<String> {
    let list = queue.as_array().unwrap().iter();
    list.map(|t| t["uri"].as_str().unwrap().to_string())
        .collect()
}

/// What a light client knows: the last state, and the queue it was sent last.
#[derive(Default)]
struct Light {
    queue: Vec<String>,
    rev: u64,
    volume: u64,
    queues_received: usize,
}

impl Light {
    fn take(&mut self, m: &Value) {
        if m["type"] != "state" {
            panic!("a light client only gets states here: {m}");
        }
        let st = &m["payload"];
        if st.get("queue").is_some() {
            self.queue = uris(&st["queue"]);
            self.rev = st["queue_rev"].as_u64().unwrap();
            self.queues_received += 1;
        }
        assert_eq!(st["queue_rev"], self.rev, "a queue the client never got");
        self.volume = st["volume"].as_u64().unwrap();
    }

    async fn settle(&mut self, ws: &mut Ws) {
        while let Some(m) = next(ws).await {
            self.take(&m);
        }
    }
}

#[tokio::test]
async fn an_ordinary_client_receives_the_whole_state_as_before_1023() {
    let f = spawn("ordinary", 3).await;
    let mut ws = connect(&f, "").await;
    let hello = next(&mut ws).await.unwrap();
    assert_eq!(hello["type"], "state");
    let whole: Value = rest(&f, None).await.json().await.unwrap();
    assert_eq!(hello["payload"], whole);
    assert_eq!(uris(&whole["queue"]).len(), 3);
    assert!(whole.get("queue_rev").is_none(), "no new field: {whole}");
    while next(&mut ws).await.is_some() {}

    f.engine.set_volume(31);
    let m = next(&mut ws).await.unwrap();
    assert_eq!(m["type"], "state");
    let whole: Value = rest(&f, None).await.json().await.unwrap();
    assert_eq!(m["payload"], whole);

    f.engine.enqueue(track(3));
    let m = next(&mut ws).await.unwrap();
    assert_eq!(m["type"], "queue");
    assert_eq!(uris(&m["payload"]).len(), 4);

    // an edit gives a queue then a state, both whole
    f.engine.remove_queue_item(0);
    let (a, b) = (next(&mut ws).await.unwrap(), next(&mut ws).await.unwrap());
    assert_eq!((&a["type"], &b["type"]), (&"queue".into(), &"state".into()));
    assert_eq!(a["payload"], b["payload"]["queue"]);
    assert_eq!(uris(&a["payload"])[0], "src://gen/0001.flac");

    // emptying stops first: that state still has the tracks
    f.engine.clear_queue();
    let (a, b) = (next(&mut ws).await.unwrap(), next(&mut ws).await.unwrap());
    assert_eq!((&a["type"], &b["type"]), (&"state".into(), &"queue".into()));
    assert_eq!(uris(&a["payload"]["queue"]).len(), 3);
    assert_eq!(uris(&b["payload"]).len(), 0);
}

#[tokio::test]
async fn a_light_client_gets_the_queue_only_when_it_changes_1023() {
    let f = spawn("light", 5).await;
    let mut ws = connect(&f, "?queue_rev=0").await;
    let mut me = Light::default();
    me.settle(&mut ws).await;
    assert_eq!((me.queue.len(), me.queues_received), (5, 1));

    for v in [10, 11, 12] {
        f.engine.set_volume(v);
    }
    me.settle(&mut ws).await;
    assert_eq!((me.volume, me.queues_received), (12, 1));

    type Edit = fn(&PlayerEngine);
    let edits: [(&str, Edit); 6] = [
        ("add", |e| e.enqueue(track(90))),
        ("play next", |e| e.enqueue_next(vec![track(91)])),
        ("move", |e| e.move_queue_item(0, 3)),
        ("remove", |e| e.remove_queue_item(1)),
        ("replace", |e| {
            e.replace_upcoming(vec![track(92), track(93)])
        }),
        ("clear", |e| e.clear_queue()),
    ];
    for (i, (what, edit)) in edits.into_iter().enumerate() {
        edit(&f.engine);
        me.settle(&mut ws).await;
        let now: Vec<_> = f
            .engine
            .state()
            .queue
            .iter()
            .map(|t| t.uri.clone())
            .collect();
        assert_eq!(me.queue, now, "{what}");
        assert_eq!(me.queues_received, i + 2, "{what}: sent once");
    }

    // the shuffle order is not the queue: nothing to send again
    f.engine.set_shuffle(true);
    me.settle(&mut ws).await;
    assert_eq!(me.queues_received, 7);
}

#[tokio::test]
async fn a_new_connection_gets_the_queue_unless_it_holds_it_1023() {
    let f = spawn("again", 4).await;
    let mut me = Light::default();
    me.settle(&mut connect(&f, "?queue_rev=0").await).await;
    assert_eq!(me.queues_received, 1);

    // same page, connection lost: it says which queue it still holds
    let back = format!("?queue_rev={}", me.rev);
    me.settle(&mut connect(&f, &back).await).await;
    assert_eq!(me.queues_received, 1);

    // changed while it was away
    f.engine.enqueue(track(9));
    me.settle(&mut connect(&f, &back).await).await;
    assert_eq!((me.queue.len(), me.queues_received), (5, 2));

    // a page that holds nothing
    let mut fresh = Light::default();
    fresh.settle(&mut connect(&f, "?queue_rev=0").await).await;
    assert_eq!(fresh.queue, me.queue);
}

#[tokio::test]
async fn the_state_route_leaves_out_a_queue_the_client_holds_1023() {
    let f = spawn("rest", 4).await;
    let first = rest(&f, Some(0)).await;
    // the service worker may keep this one: it is whole
    assert!(!first.headers().contains_key("cache-control"));
    let mut first: Value = first.json().await.unwrap();
    let rev = first["queue_rev"].as_u64().unwrap();

    let same = rest(&f, Some(rev)).await;
    assert_eq!(same.headers()["cache-control"], "no-store");
    let mut same: Value = same.json().await.unwrap();
    assert!(same.get("queue").is_none(), "{same}");

    // apart from the queue, both are the ordinary answer
    let whole: Value = rest(&f, None).await.json().await.unwrap();
    same["queue"] = first["queue"].clone();
    for light in [&mut first, &mut same] {
        light.as_object_mut().unwrap().remove("queue_rev");
        assert_eq!(*light, whole);
    }

    f.engine.enqueue(track(9));
    let changed: Value = rest(&f, Some(rev)).await.json().await.unwrap();
    assert_eq!(uris(&changed["queue"]).len(), 5);
}

/// Tracks added by one request are one edit. One edit per track copied the
/// whole queue each time a reader still held it.
#[tokio::test]
async fn one_request_adds_all_its_tracks_in_one_edit_1023() {
    let f = spawn("batch", 2).await;
    let music = f.root.join("music");
    std::fs::create_dir_all(music.join("empty")).unwrap();
    for i in 0..30 {
        std::fs::write(music.join(format!("{i:02}.flac")), b"").unwrap();
    }
    let post = async |route: &str, body: Value| -> Value {
        let url = format!("http://{}{route}", f.addr);
        let r = reqwest::Client::new().post(url).json(&body).send().await;
        r.unwrap().error_for_status().unwrap().json().await.unwrap()
    };
    let source = serde_json::json!({
        "id": "disk", "name": "Disk", "kind": "local", "enabled": true,
        "path": music.to_str().unwrap(),
    });
    post("/api/sources", source).await;
    let mut ws = connect(&f, "").await;
    while next(&mut ws).await.is_some() {}

    let mut expected = uris(&rest(&f, None).await.json::<Value>().await.unwrap()["queue"]);
    let listed: Vec<String> = (100..140).map(|i| track(i).uri).collect();
    let added = post(
        "/api/queue/append",
        serde_json::json!({ "uris": listed.clone() }),
    )
    .await;
    expected.extend(listed);
    assert_eq!(added["added"], 40);
    assert_eq!(uris(&added["state"]["queue"]), expected);
    let m = next(&mut ws).await.unwrap();
    assert_eq!(
        (&m["type"], uris(&m["payload"])),
        (&"queue".into(), expected.clone())
    );
    assert_eq!(next(&mut ws).await, None, "one message for 40 tracks");

    let folder = |uri: &str| serde_json::json!({ "uri": uri });
    let st = post("/api/queue/add", folder("src://disk/")).await;
    expected.extend((0..30).map(|i| format!("src://disk/{i:02}.flac")));
    assert_eq!(uris(&st["queue"]), expected);
    let m = next(&mut ws).await.unwrap();
    assert_eq!(
        (&m["type"], uris(&m["payload"])),
        (&"queue".into(), expected.clone())
    );
    assert_eq!(next(&mut ws).await, None, "one message for a folder");

    // nothing to add: not an edit
    post("/api/queue/add", folder("src://disk/empty")).await;
    post("/api/queue/append", serde_json::json!({ "uris": [""] })).await;
    assert_eq!(next(&mut ws).await, None);
}

/// 300 edits while a client does not read: more than the channel keeps, and
/// each of them a different queue. It must end on the right one.
#[tokio::test]
async fn a_client_that_lagged_ends_on_the_right_queue_1023() {
    let f = spawn("lag", 50).await;
    let mut ws = connect(&f, "?queue_rev=0").await;
    for i in 0..300 {
        f.engine.enqueue(track(1000 + i));
    }
    let mut me = Light::default();
    me.settle(&mut ws).await;
    assert_eq!(me.queue.len(), 350);
    assert_eq!(me.queue[349], "src://gen/1299.flac");
}
