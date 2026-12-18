//! Integration test (#769): a single archive.org track played from Parcourir
//! keeps the tags resolved by `ArchiveSource::stat` (title, artist, album,
//! track, `external_url`) instead of its raw file path, and refreshes an
//! older library copy recorded without tags. `AURIS_ARCHIVE_API` points the
//! source at a local mock of archive.org.

use std::io::{Read, Write};
use std::sync::Arc;

use auris_core::{Source, SourceKind, Track};
use auris_library::Library;
use auris_player::PlayerEngine;
use auris_sources::SourcesManager;
use auris_updater::{Updater, UpdaterConfig};
use auris_web::{AppState, router};

const NAME: &str = "Joni Mitchell - Blue (DCC Gold, GZS 1132) DSD128/01 All I Want.dsf";

const ITEM_META: &str = r#"{"metadata": {"identifier": "joni-blue", "creator": "Joni Mitchell", "title": "Blue", "year": "1971"}, "files": [{"name": "Joni Mitchell - Blue (DCC Gold, GZS 1132) DSD128/01 All I Want.dsf", "size": "150000000", "track": "1"}, {"name": "Joni Mitchell - Blue (DCC Gold, GZS 1132) DSD128/02 My Old Man.dsf"}, {"name": "cover.jpg"}]}"#;

/// archive.org mock: `metadata/<id>` answers the item's JSON, `download/…`
/// a few bytes (decoding fails but the queue keeps the track, like the
/// Qobuz test of #714), anything else a 404.
fn spawn_archive_mock() -> String {
    let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let port = listener.local_addr().unwrap().port();
    std::thread::spawn(move || {
        for sock in listener.incoming() {
            let Ok(mut sock) = sock else { continue };
            let mut buf = [0u8; 16384];
            let n = sock.read(&mut buf).unwrap_or(0);
            let req = String::from_utf8_lossy(&buf[..n]);
            let (status, body) = if req.contains("/metadata/joni-blue") {
                ("200 OK", ITEM_META)
            } else if req.contains("/download/") {
                ("200 OK", "not really dsf audio bytes")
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
    format!("http://127.0.0.1:{port}")
}

#[tokio::test]
async fn play_archive_file_keeps_source_tags_769() {
    // #769: AURIS_ARCHIVE_API redirects the archive source at the mock
    let base = spawn_archive_mock();
    unsafe { std::env::set_var("AURIS_ARCHIVE_API", &base) };
    let root = std::env::temp_dir().join(format!(
        "auris-play-archive-{}-{}",
        std::process::id(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos()
    ));
    std::fs::create_dir_all(&root).unwrap();
    let src = Source {
        id: "arc".into(),
        name: "Archive".into(),
        kind: SourceKind::Archive,
        enabled: true,
    };
    let sources = Arc::new(SourcesManager::new(vec![src]).unwrap());
    let library = Arc::new(Library::open(&root.join("db"), sources.clone()).unwrap());
    // older copy recorded by a previous tag-less play: raw file path
    let uri = format!("src://arc/file/joni-blue/{NAME}");
    let mut stale = Track::new(uri.clone(), "arc".into());
    stale.title = NAME.into();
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
        .json(&serde_json::json!({ "uri": uri, "title": NAME }))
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
    assert_eq!(t["title"], "All I Want", "{t}");
    assert_eq!(t["artist"], "Joni Mitchell");
    assert_eq!(
        t["album"],
        "Joni Mitchell - Blue (DCC Gold, GZS 1132) DSD128"
    );
    assert_eq!(t["external_url"], "https://archive.org/details/joni-blue");
    // same library id: the tag-less copy was refreshed by stat's tags
    assert_eq!(t["id"], stale.id.as_str());
    let saved = library.track(&stale.id).unwrap();
    assert_eq!(saved.title, "All I Want");
    assert_eq!(saved.artist, "Joni Mitchell");

    let _ = std::fs::remove_dir_all(&root);
}
