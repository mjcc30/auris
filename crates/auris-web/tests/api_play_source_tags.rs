//! Integration test (#714): a track played from a cloud catalogue keeps the
//! source's tags (title, artist, album, link) instead of its display name,
//! even when the library holds an older copy named after that display name.

use std::io::{Read, Write};
use std::sync::Arc;

use auris_core::{Source, SourceKind, Track};
use auris_library::Library;
use auris_player::PlayerEngine;
use auris_sources::SourcesManager;
use auris_updater::{Updater, UpdaterConfig};
use auris_web::{AppState, router};

const TRACK_GET: &str = r#"{"id":77,"title":"Aerials","performer":{"name":"System of a Down"},"duration":235,"track_number":14,"maximum_sampling_rate":44.1,"maximum_bit_depth":16,"album":{"title":"Toxicity","image":{"large":"https://cdn/t.jpg"}}}"#;

/// Qobuz API mock: login and track/get answer, anything else is a 404.
fn spawn_qobuz_mock() -> String {
    let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let port = listener.local_addr().unwrap().port();
    std::thread::spawn(move || {
        for sock in listener.incoming() {
            let Ok(mut sock) = sock else { continue };
            let mut buf = [0u8; 16384];
            let n = sock.read(&mut buf).unwrap_or(0);
            let req = String::from_utf8_lossy(&buf[..n]);
            let (status, body) = if req.contains("/user/login") {
                ("200 OK", r#"{"user_auth_token":"T","user":{"id":42}}"#)
            } else if req.contains("/track/get?track_id=77") {
                ("200 OK", TRACK_GET)
            } else {
                ("404 Not Found", "{}")
            };
            let _ = sock.write_all(
                format!(
                    "HTTP/1.1 {status}\r\ncontent-type: application/json\r\ncontent-length: {}\r\nconnection: close\r\n\r\n{body}",
                    body.len()
                )
                .as_bytes(),
            );
        }
    });
    format!("http://127.0.0.1:{port}/api.json/0.2")
}

#[tokio::test]
async fn play_qobuz_track_keeps_source_tags_and_library_id_714() {
    let root = std::env::temp_dir().join(format!(
        "auris-play-tags-{}-{}",
        std::process::id(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos()
    ));
    std::fs::create_dir_all(&root).unwrap();
    let src = Source {
        id: "q1".into(),
        name: "Qobuz".into(),
        kind: SourceKind::Qobuz {
            user: "u".into(),
            password: "p".into(),
            quality: "hires".into(),
            app_id: Some("1".into()),
            // set, so the signer never fetches the real web player
            app_secret: Some("xx".into()),
            api_base: Some(spawn_qobuz_mock()),
        },
        enabled: true,
    };
    let sources = Arc::new(SourcesManager::new(vec![src]).unwrap());
    let library = Arc::new(Library::open(&root.join("db"), sources.clone()).unwrap());
    // older copy recorded by a previous play: display name only
    let uri = "src://q1/track/77";
    let mut stale = Track::new(uri.into(), "q1".into());
    stale.title = "System of a Down — Aerials".into();
    stale.finalize_keys();
    library.upsert_track(&stale).unwrap();

    let engine = PlayerEngine::start(sources.clone(), None, 80, false);
    let updater = Arc::new(Updater::new(UpdaterConfig {
        repo_owner: "mjcc30".into(),
        repo_name: "auris".into(),
        bin_name: "auris".into(),
        current_version: "0.1.0".into(),
        auto_check: false,
        ..Default::default()
    }));
    let state = AppState::new(engine, library.clone(), sources, updater, root.clone());
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    tokio::spawn(async move {
        axum::serve(listener, router(state)).await.unwrap();
    });

    let http = reqwest::Client::new();
    http.post(format!("http://{addr}/api/player/play"))
        .json(&serde_json::json!({ "uri": uri, "title": "System of a Down — Aerials" }))
        .send()
        .await
        .unwrap()
        .error_for_status()
        .unwrap();
    // the command is asynchronous: wait until the queue is filled
    let mut t = serde_json::Value::Null;
    for _ in 0..100 {
        let st: serde_json::Value = http
            .get(format!("http://{addr}/api/state"))
            .send()
            .await
            .unwrap()
            .json()
            .await
            .unwrap();
        t = st["queue"][0].clone();
        if !t.is_null() {
            break;
        }
        tokio::time::sleep(std::time::Duration::from_millis(50)).await;
    }
    assert_eq!(t["title"], "Aerials", "{t}");
    assert_eq!(t["artist"], "System of a Down");
    assert_eq!(t["album"], "Toxicity");
    assert_eq!(t["external_url"], "https://open.qobuz.com/track/77");
    assert_eq!(t["format"]["sample_rate"], 44100, "{t}");
    // same library id: share / lyrics / infos lookups keep working
    assert_eq!(t["id"], stale.id.as_str());
    let saved = library.track(&stale.id).unwrap();
    assert_eq!(saved.album, "Toxicity");

    let _ = std::fs::remove_dir_all(&root);
}
