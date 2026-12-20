//! #582 — Spotify links: `POST /api/spotify/resolve` turns a link into queue
//! tracks; a `spotify:track:` track is played without entering the library.

use std::sync::Arc;

use auris_library::Library;
use auris_player::PlayerEngine;
use auris_sources::SourcesManager;
use auris_updater::{Updater, UpdaterConfig};
use auris_web::{AppState, router};

fn unique_tmp(tag: &str) -> std::path::PathBuf {
    let nanos = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap()
        .as_nanos();
    std::env::temp_dir().join(format!("auris-{tag}-{}-{nanos}", std::process::id()))
}

async fn spawn_server(tag: &str) -> (String, Arc<Library>) {
    let root = unique_tmp(tag);
    std::fs::create_dir_all(&root).unwrap();
    let sources = Arc::new(SourcesManager::new(vec![]).unwrap());
    let library = Arc::new(Library::open(&root.join("db"), sources.clone()).unwrap());
    let engine = PlayerEngine::start(sources.clone(), None, 80, false);
    let updater = Arc::new(Updater::new(UpdaterConfig {
        repo_owner: "mjcc30".into(),
        repo_name: "auris".into(),
        bin_name: "auris".into(),
        current_version: "0.1.0".into(),
        auto_check: false,
        ..Default::default()
    }));
    let state = AppState::new(engine, library.clone(), sources, updater, root);
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    tokio::spawn(async move {
        axum::serve(listener, router(state)).await.unwrap();
    });
    (format!("http://{addr}"), library)
}

const TRACK: &str = "spotify:track:4cOdK2wGLETKBW3PvgPWqT";

#[tokio::test]
async fn resolve_refuses_other_links_582() {
    let (base, _) = spawn_server("spotify-refuse").await;
    let resp = reqwest::Client::new()
        .post(format!("{base}/api/spotify/resolve"))
        .json(&serde_json::json!({"url": "https://example.com/track/4cOdK2wGLETKBW3PvgPWqT"}))
        .send()
        .await
        .unwrap();
    assert_eq!(resp.status(), 400);
    let body: serde_json::Value = resp.json().await.unwrap();
    assert!(
        body["error"].as_str().unwrap().contains("Spotify"),
        "{body}"
    );
}

#[tokio::test]
async fn spotify_track_is_played_without_entering_the_library_582() {
    let (base, library) = spawn_server("spotify-play").await;
    let mut track = auris_core::Track::new(TRACK.into(), "spotify".into());
    track.title = "Never Gonna Give You Up".into();
    let resp = reqwest::Client::new()
        .post(format!("{base}/api/player/play"))
        .json(&serde_json::json!({"queue": [track], "index": 0}))
        .send()
        .await
        .unwrap();
    assert_eq!(resp.status(), 200);
    assert!(library.get_by_uri(TRACK).is_none());
    // same when played by URI (MPD clients, probe tool)
    let resp = reqwest::Client::new()
        .post(format!("{base}/api/player/play"))
        .json(&serde_json::json!({"uri": TRACK}))
        .send()
        .await
        .unwrap();
    assert_eq!(resp.status(), 200);
    assert!(library.get_by_uri(TRACK).is_none());
}

#[tokio::test]
async fn a_chosen_copy_is_kept_and_forgotten_832() {
    let (base, _) = spawn_server("spotify-match").await;
    let http = reqwest::Client::new();
    let put = |chosen: &str| {
        http.put(format!("{base}/api/spotify/match"))
            .json(&serde_json::json!({"uri": TRACK, "chosen": chosen}))
            .send()
    };
    // the copy must come from a configured source
    let resp = put("src://yt/video/dQw4w9WgXcQ").await.unwrap();
    assert_eq!(resp.status(), 400);
    let resp = put("https://example.com/never.flac").await.unwrap();
    assert_eq!(resp.status(), 200);
    let body: serde_json::Value = resp.json().await.unwrap();
    assert_eq!(body["chosen"], "https://example.com/never.flac", "{body}");
    // an album is not a track
    let resp = http
        .put(format!("{base}/api/spotify/match"))
        .json(&serde_json::json!({"uri": "spotify:album:4cOdK2wGLETKBW3PvgPWqT", "chosen": "https://example.com/a.flac"}))
        .send()
        .await
        .unwrap();
    assert_eq!(resp.status(), 400);

    let forget = || {
        http.delete(format!("{base}/api/spotify/match"))
            .query(&[("uri", TRACK)])
            .send()
    };
    let body: serde_json::Value = forget().await.unwrap().json().await.unwrap();
    assert_eq!(body["removed"], true, "{body}");
    let body: serde_json::Value = forget().await.unwrap().json().await.unwrap();
    assert_eq!(body["removed"], false, "{body}");
}

#[tokio::test]
async fn candidates_refuse_what_is_not_a_track_832() {
    let (base, _) = spawn_server("spotify-candidates").await;
    let resp = reqwest::Client::new()
        .get(format!("{base}/api/spotify/candidates"))
        .query(&[("uri", "spotify:album:4cOdK2wGLETKBW3PvgPWqT")])
        .send()
        .await
        .unwrap();
    assert_eq!(resp.status(), 400);
}

/// Live check: `cargo test -p auris-web --test api_spotify_links -- --ignored`.
#[tokio::test]
#[ignore = "network: open.spotify.com"]
async fn live_resolve_gives_queue_tracks_582() {
    let (base, _) = spawn_server("spotify-live").await;
    let body: serde_json::Value = reqwest::Client::new()
        .post(format!("{base}/api/spotify/resolve"))
        .json(
            &serde_json::json!({"url": format!("https://open.spotify.com/track/{}", &TRACK[14..])}),
        )
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    assert_eq!(body["kind"], "track", "{body}");
    assert_eq!(body["tracks"][0]["uri"], TRACK);
    assert_eq!(body["tracks"][0]["artist"], "Rick Astley");
}
