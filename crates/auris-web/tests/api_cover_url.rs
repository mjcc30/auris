//! Integration tests: `cover_url` must only be exposed when a cover is
//! actually stored, otherwise `GET /api/library/cover/{id}` 404s in a burst
//! and spams the browser console (#372). `get_cover` answers 204 No Content
//! instead of 404 when there is no stored art (option A+C of #372).

use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};

use auris_core::{Source, Track};
use auris_library::Library;
use auris_player::PlayerEngine;
use auris_sources::SourcesManager;
use auris_updater::{Updater, UpdaterConfig};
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

fn make_track(uri: &str, artist: &str, album: &str, title: &str, has_cover: bool) -> Track {
    let mut t = Track::new(format!("src://local1/{uri}"), "local1".into());
    t.artist = artist.into();
    t.album_artist = artist.into();
    t.album = album.into();
    t.title = title.into();
    t.genre = Some("Rock".into());
    t.year = Some(1997);
    t.duration_secs = Some(60.0);
    t.has_cover = has_cover;
    t.finalize_keys();
    t
}

async fn spawn_server() -> (String, Arc<Library>) {
    let root = unique_tmp("coverurl");
    std::fs::create_dir_all(&root).unwrap();
    let src = Source::new_local("local1", root.to_str().unwrap());
    let sources = Arc::new(SourcesManager::new(vec![src]).unwrap());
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
    let state = AppState::new(engine, library.clone(), sources, updater, root.clone());
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    tokio::spawn(async move {
        axum::serve(listener, router(state)).await.unwrap();
    });
    (format!("http://{addr}"), library)
}

#[tokio::test]
async fn cover_url_null_quand_pochette_non_stockee() {
    let (base, library) = spawn_server().await;
    let http = reqwest::Client::new();
    // has_cover=true but no cover bytes stored: the exact 404-spam scenario.
    let t = make_track("a/1.flac", "Radiohead", "OK Computer", "Airbag", true);
    let track_id = t.id.clone();
    library.upsert_track(&t).unwrap();

    let facets = http
        .get(format!("{base}/api/library/facets"))
        .send()
        .await
        .unwrap()
        .json::<serde_json::Value>()
        .await
        .unwrap();
    let rock = facets["genres"]
        .as_array()
        .unwrap()
        .iter()
        .find(|g| g["name"] == "Rock")
        .expect("genre Rock")
        .clone();
    assert!(
        rock["cover_url"].is_null(),
        "cover_url doit être null sans pochette stockée, reçu: {rock}"
    );

    // get_cover: 204 No Content (pas de bruit console), jamais 404.
    let r = http
        .get(format!("{base}/api/library/cover/{track_id}"))
        .send()
        .await
        .unwrap();
    assert_eq!(r.status().as_u16(), 204, "pas de 404 sur cover absent");
}

#[tokio::test]
async fn cover_url_present_quand_pochette_stockee() {
    let (base, library) = spawn_server().await;
    let http = reqwest::Client::new();
    let t = make_track("a/1.flac", "Radiohead", "OK Computer", "Airbag", true);
    let track_id = t.id.clone();
    library.upsert_track(&t).unwrap();
    // 1x1 PNG transparent
    let png: &[u8] = &[
        0x89, 0x50, 0x4E, 0x47, 0x0D, 0x0A, 0x1A, 0x0A, 0x00, 0x00, 0x00, 0x0D, 0x49, 0x48, 0x44,
        0x52, 0x00, 0x00, 0x00, 0x01, 0x00, 0x00, 0x00, 0x01, 0x08, 0x06, 0x00, 0x00, 0x00, 0x1F,
        0x15, 0xC4, 0x89, 0x0D, 0x00, 0x00, 0x00, 0x0A, 0x49, 0x44, 0x41, 0x54, 0x78, 0x9C, 0x63,
        0x00, 0x01, 0x00, 0x00, 0x05, 0x00, 0x01, 0x0D, 0x0A, 0x2D, 0xB4, 0x00, 0x00, 0x00, 0x00,
        0x49, 0x45, 0x4E, 0x44, 0xAE, 0x42, 0x60, 0x82,
    ];
    library.put_cover(&track_id, png).unwrap();

    let facets = http
        .get(format!("{base}/api/library/facets"))
        .send()
        .await
        .unwrap()
        .json::<serde_json::Value>()
        .await
        .unwrap();
    let rock = facets["genres"]
        .as_array()
        .unwrap()
        .iter()
        .find(|g| g["name"] == "Rock")
        .expect("genre Rock")
        .clone();
    assert_eq!(
        rock["cover_url"].as_str(),
        Some(format!("/api/library/cover/{track_id}").as_str()),
        "cover_url présent quand la pochette est stockée"
    );

    let r = http
        .get(format!("{base}/api/library/cover/{track_id}"))
        .send()
        .await
        .unwrap();
    assert_eq!(r.status().as_u16(), 200);
    assert_eq!(r.headers().get("content-type").unwrap(), "image/jpeg");
}
