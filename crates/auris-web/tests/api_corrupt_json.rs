//! Corrupted JSON files of the data directory are kept, never overwritten (#600).

use std::path::Path;
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};

use auris_library::Library;
use auris_player::PlayerEngine;
use auris_sources::SourcesManager;
use auris_updater::{Updater, UpdaterConfig};
use auris_web::{AppState, router};
use serde_json::json;

const FILES: [&str; 4] = [
    "radios.json",
    "podcasts.json",
    "multiroom.json",
    "downloads.json",
];
const BROKEN: &str = "{\"my data\": ";

fn unique_tmp() -> std::path::PathBuf {
    static SEQ: AtomicU64 = AtomicU64::new(0);
    let n = SEQ.fetch_add(1, Ordering::Relaxed);
    let d = std::env::temp_dir().join(format!("auris-corrupt-{}-{n}", std::process::id()));
    let _ = std::fs::remove_dir_all(&d);
    std::fs::create_dir_all(&d).unwrap();
    d
}

async fn spawn(root: &Path) -> String {
    let sources = Arc::new(SourcesManager::new(vec![]).unwrap());
    let library = Arc::new(Library::open(root, sources.clone()).unwrap());
    let engine = PlayerEngine::start(sources.clone(), None, 80, false);
    let updater = Arc::new(Updater::new(UpdaterConfig {
        repo_owner: "mjcc30".into(),
        repo_name: "auris".into(),
        bin_name: "auris".into(),
        current_version: "0.1.0".into(),
        auto_check: false,
        ..Default::default()
    }));
    let state = AppState::new(engine, library, sources, updater, root.to_path_buf());
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    tokio::spawn(async move {
        axum::serve(listener, router(state)).await.unwrap();
    });
    format!("http://{addr}")
}

/// One write on each store; returns the status of the radio and podcast ones.
async fn write_all(base: &str) -> [u16; 2] {
    let http = reqwest::Client::new();
    let post = |path: &str, body: serde_json::Value| {
        let req = http.post(format!("{base}{path}")).json(&body);
        async move { req.send().await.unwrap().status().as_u16() }
    };
    let radio = post(
        "/api/radios",
        json!({"name": "R", "url": "http://127.0.0.1:1/r"}),
    )
    .await;
    let podcast = post(
        "/api/podcasts/subscribe",
        json!({"feed_url": "http://127.0.0.1:1/feed"}),
    )
    .await;
    assert_eq!(
        post("/api/multiroom/groups", json!({"name": "G"})).await,
        200
    );
    [radio, podcast]
}

#[tokio::test]
async fn corrupted_files_are_kept_aside_600() {
    let root = unique_tmp();
    for f in FILES {
        std::fs::write(root.join(f), BROKEN).unwrap();
    }
    // an earlier copy must survive too
    std::fs::write(root.join("radios.json.corrupt"), "older").unwrap();
    let base = spawn(&root).await;

    assert_eq!(write_all(&base).await, [200, 200]);

    let read = |name: &str| std::fs::read_to_string(root.join(name)).unwrap_or_default();
    assert_eq!(read("radios.json.corrupt"), "older");
    assert_eq!(read("radios.json.corrupt.1"), BROKEN);
    for f in &FILES[1..] {
        assert_eq!(read(&format!("{f}.corrupt")), BROKEN, "{f}");
    }
    for f in &FILES[..3] {
        assert!(
            read(f).contains("\"name\"") || read(f).contains("\"title\""),
            "{f}"
        );
    }
    let _ = std::fs::remove_dir_all(&root);
}

/// A file that cannot even be read is neither renamed nor written over.
#[tokio::test]
async fn unreadable_files_are_left_alone_600() {
    let root = unique_tmp();
    // a directory fails to read on every platform
    for f in FILES {
        std::fs::create_dir_all(root.join(f).join("keep")).unwrap();
    }
    let base = spawn(&root).await;

    assert!(write_all(&base).await.iter().all(|s| *s >= 400));

    for f in FILES {
        assert!(root.join(f).join("keep").is_dir(), "{f}");
    }
    let _ = std::fs::remove_dir_all(&root);
}
