//! #1016: `POST /api/player/play` takes a whole track list and accepts 32 MiB;
//! every other route keeps axum's 2 MB.

use std::sync::Arc;

use auris_core::Track;
use auris_library::Library;
use auris_player::PlayerEngine;
use auris_sources::SourcesManager;
use auris_updater::{Updater, UpdaterConfig};
use auris_web::{AppState, router};
use tokio::io::{AsyncReadExt, AsyncWriteExt};

const MIB: usize = 1024 * 1024;

fn unique_tmp() -> std::path::PathBuf {
    use std::sync::atomic::{AtomicU64, Ordering};
    static SEQ: AtomicU64 = AtomicU64::new(0);
    let n = SEQ.fetch_add(1, Ordering::Relaxed);
    let nanos = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap()
        .as_nanos();
    std::env::temp_dir().join(format!(
        "auris-longlists-{}-{nanos}-{n}",
        std::process::id()
    ))
}

async fn spawn_server(token: Option<&str>) -> String {
    let root = unique_tmp();
    std::fs::create_dir_all(root.join("music")).unwrap();
    let src = auris_core::Source::new_local("local1", root.join("music").to_str().unwrap());
    let sources = Arc::new(SourcesManager::new(vec![src]).unwrap());
    let library = Arc::new(Library::open(&root.join("db"), sources.clone()).unwrap());
    let engine = PlayerEngine::start(sources.clone(), None, 0, false);
    let updater = Arc::new(Updater::new(UpdaterConfig {
        repo_owner: "mjcc30".into(),
        repo_name: "auris".into(),
        bin_name: "auris".into(),
        current_version: "0.1.0".into(),
        auto_check: false,
        ..Default::default()
    }));
    let state = AppState::new(engine, library, sources, updater, root.clone());
    if let Some(t) = token {
        state.settings.write().unwrap().system.access_token = Some(t.to_string());
    }
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    tokio::spawn(async move {
        axum::serve(listener, router(state)).await.unwrap();
    });
    format!("http://{addr}")
}

async fn post(base: &str, path: &str, body: String) -> reqwest::Response {
    reqwest::Client::new()
        .post(format!("{base}{path}"))
        .header("content-type", "application/json")
        .body(body)
        .send()
        .await
        .unwrap()
}

/// A body of at least `bytes` bytes that each of the routes below can parse.
fn padded(bytes: usize) -> String {
    let pad = "x".repeat(bytes);
    format!(r#"{{"name":"{pad}","uris":[],"queue":[]}}"#)
}

/// The size of 16,000 tracks with long titles, on fewer tracks: a debug build
/// takes a minute to record 16,000 of them.
#[tokio::test]
async fn play_takes_a_list_far_over_2_mb_1016() {
    let base = spawn_server(None).await;
    let queue: Vec<Track> = (0..1_000)
        .map(|i| {
            let uri = format!("src://local1/{i:05}.flac");
            let mut t = Track::new(uri, "local1".into());
            t.title = "Symphonie en ré mineur, adagio. ".repeat(480);
            t
        })
        .collect();
    let body = serde_json::json!({ "queue": queue, "index": 0 }).to_string();
    assert!(body.len() > 15 * MIB, "body is {} bytes", body.len());

    let res = post(&base, "/api/player/play", body).await;

    assert_eq!(res.status(), 200);
    // the engine takes the queue after the answer
    let mut len = 0;
    for _ in 0..100 {
        let url = format!("{base}/api/queue");
        let now: Vec<Track> = reqwest::get(url).await.unwrap().json().await.unwrap();
        len = now.len();
        if len > 0 {
            break;
        }
        tokio::time::sleep(std::time::Duration::from_millis(100)).await;
    }
    assert_eq!(len, 1_000);
}

#[tokio::test]
async fn play_refuses_more_than_32_mib_with_a_message_1016() {
    let base = spawn_server(None).await;

    let res = post(&base, "/api/player/play", padded(32 * MIB)).await;

    assert_eq!(res.status(), 413);
    let body: serde_json::Value = res.json().await.unwrap();
    assert_eq!(
        body["error"],
        "track list too long: a request is limited to 32 MiB"
    );
}

/// `queue/append` adds its tracks one by one, each publishing the whole
/// queue: it must not take a longer list before that changes.
#[tokio::test]
async fn other_routes_keep_the_2_mb_limit_1016() {
    let base = spawn_server(None).await;
    for path in ["/api/playlists", "/api/queue/append", "/api/queue"] {
        let res = post(&base, path, padded(2 * MIB)).await;
        assert_eq!(res.status(), 413, "{path}");
    }
}

/// The access token is checked before the body is read: the refusal comes
/// while the announced 30 MB are still unsent.
#[tokio::test]
async fn an_unknown_caller_is_refused_before_its_body_is_read_1016() {
    let base = spawn_server(Some("motdepasse-solide-1")).await;
    let addr = base.strip_prefix("http://").unwrap();
    let mut socket = tokio::net::TcpStream::connect(addr).await.unwrap();
    let head = format!(
        "POST /api/player/play HTTP/1.1\r\nHost: {addr}\r\n\
         Content-Type: application/json\r\nContent-Length: 30000000\r\n\r\n"
    );
    socket.write_all(head.as_bytes()).await.unwrap();

    let mut answer = [0u8; 12];
    tokio::time::timeout(
        std::time::Duration::from_secs(10),
        socket.read_exact(&mut answer),
    )
    .await
    .expect("no answer before the body")
    .unwrap();

    assert_eq!(&answer, b"HTTP/1.1 401");
}
