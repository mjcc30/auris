//! Integration tests of the update endpoints (#309): GET /api/system/update
//! must always return a well-formed UpdateInfo (with `error` on failure, never
//! a bare `{ "error": ... }`), the channel endpoint must switch + persist, and
//! the restart endpoint must answer `{ ok, message }`.

use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};

use auris_core::{Source, UpdateInfo};
use auris_library::Library;
use auris_player::PlayerEngine;
use auris_sources::SourcesManager;
use auris_updater::{UpdateChannel, Updater, UpdaterConfig};
use auris_web::{AppState, router};

fn unique_tmp(tag: &str) -> std::path::PathBuf {
    static SEQ: AtomicU64 = AtomicU64::new(0);
    let n = SEQ.fetch_add(1, Ordering::Relaxed);
    let nanos = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap()
        .as_nanos();
    std::env::temp_dir().join(format!("auris-{tag}-{}-{nanos}-{n}", std::process::id()))
}

struct Fixture {
    base: String,
    updater: Arc<Updater>,
    channel_calls: Arc<Mutex<Vec<String>>>,
}

async fn spawn() -> Fixture {
    // #422: the restart endpoint must not exec the test binary (loop);
    // Safety: test-only env var read by Updater::restart_self only.
    unsafe { std::env::set_var("AURIS_NO_SELF_RESTART", "1") };
    let root = unique_tmp("webupdate");
    let music = root.join("music");
    std::fs::create_dir_all(&music).unwrap();
    std::fs::write(music.join("t1.wav"), b"RIFF....").unwrap();

    let src = Source::new_local("local1", music.to_str().unwrap());
    let sources = Arc::new(SourcesManager::new(vec![src]).unwrap());
    let library = Arc::new(Library::open(&root, sources.clone()).unwrap());
    let engine = PlayerEngine::start(sources.clone(), None, 80, false);

    let updater = Arc::new(Updater::new(UpdaterConfig {
        repo_owner: "mjcc30".into(),
        repo_name: "auris".into(),
        bin_name: "auris".into(),
        current_version: "0.9.0".into(),
        auto_check: false,
        ..Default::default()
    }));

    let channel_calls: Arc<Mutex<Vec<String>>> = Arc::new(Mutex::new(Vec::new()));
    let channel_calls2 = channel_calls.clone();
    let channel_sink = Arc::new(move |ch: String| {
        channel_calls2.lock().unwrap().push(ch);
    });

    let mut state = AppState::new(engine, library, sources, updater.clone(), root.clone());
    state.channel_sink = Some(channel_sink);

    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    tokio::spawn(async move {
        axum::serve(listener, router(state)).await.unwrap();
    });
    Fixture {
        base: format!("http://{addr}"),
        updater,
        channel_calls,
    }
}

#[tokio::test]
async fn get_update_with_failed_check_returns_well_formed_info() {
    let f = spawn().await;
    // Simulate a failed check (e.g. no stable release published): the API
    // must still return a full UpdateInfo shape with the error field (#309).
    *f.updater.last_check.lock().unwrap() = Some(UpdateInfo::errored(
        "0.9.0",
        "stable",
        "aucune release stable",
    ));
    let http = reqwest::Client::new();
    let v: serde_json::Value = http
        .get(format!("{}/api/system/update", f.base))
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    assert_eq!(v["current_version"], "0.9.0");
    assert_eq!(v["latest_version"], "");
    assert_eq!(v["update_available"], false);
    assert_eq!(v["channel"], "stable");
    assert_eq!(v["error"], "aucune release stable");
    // and it deserializes into UpdateInfo (UI contract)
    let info: UpdateInfo = serde_json::from_value(v).unwrap();
    assert_eq!(info.error.as_deref(), Some("aucune release stable"));
}

#[tokio::test]
async fn post_update_channel_switches_persists_and_clears_check() {
    let f = spawn().await;
    *f.updater.last_check.lock().unwrap() = Some(UpdateInfo::errored("0.9.0", "nightly", "x"));
    let http = reqwest::Client::new();
    let v: serde_json::Value = http
        .post(format!("{}/api/system/update/channel", f.base))
        .json(&serde_json::json!({ "channel": "stable" }))
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    assert_eq!(v["ok"], true);
    assert_eq!(v["channel"], "stable");
    assert_eq!(f.updater.channel(), UpdateChannel::Stable);
    assert!(f.updater.last_check.lock().unwrap().is_none());
    assert_eq!(
        f.channel_calls.lock().unwrap().as_slice(),
        &["stable".to_string()]
    );
}

#[tokio::test]
async fn post_update_restart_answers_ok_shape() {
    let f = spawn().await;
    let http = reqwest::Client::new();
    let v: serde_json::Value = http
        .post(format!("{}/api/system/update/restart", f.base))
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    // no service in the test env: ok=false is fine, but the shape must hold
    assert!(v.get("ok").is_some());
    assert!(v.get("message").is_some());
}
