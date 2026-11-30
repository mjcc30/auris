//! Tests d'intégration: stats d'écoute (#108) — `GET /api/listens/stats`
//! (top titres/artistes/albums sur une période) et garde-fou
//! `POST /api/listenbrainz/test` sans token.

use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::Arc;

use auris_core::{Source, Track};
use auris_library::Library;
use auris_player::PlayerEngine;
use auris_sources::SourcesManager;
use auris_updater::{Updater, UpdaterConfig};
use auris_web::{router, AppState};

fn unique_tmp(tag: &str) -> std::path::PathBuf {
    static SEQ: AtomicU64 = AtomicU64::new(0);
    let n = SEQ.fetch_add(1, Ordering::Relaxed);
    let nanos = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap()
        .as_nanos();
    std::env::temp_dir().join(format!("auris-{tag}-{}-{nanos}-{n}", std::process::id()))
}

fn make_track(uri: &str, artist: &str, album: &str, title: &str) -> Track {
    let mut t = Track::new(format!("src://local1/{uri}"), "local1".into());
    t.artist = artist.into();
    t.album_artist = artist.into();
    t.album = album.into();
    t.title = title.into();
    t.duration_secs = Some(60.0);
    t.finalize_keys();
    t
}

async fn spawn_server() -> (String, Arc<Library>) {
    let root = unique_tmp("listens");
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
async fn listen_stats_agrege_historique_par_periode() {
    let (base, library) = spawn_server().await;
    let http = reqwest::Client::new();

    let t1 = make_track("a/1.wav", "Artiste A", "Album A", "Morceau 1");
    let t2 = make_track("a/2.wav", "Artiste A", "Album A", "Morceau 2");
    let t3 = make_track("b/1.wav", "Artiste B", "Album B", "Morceau 3");
    for t in [&t1, &t2, &t3] {
        library.upsert_track(t).unwrap();
    }
    // record_play déduplique les consécutifs : on entrelace (t1 x3 au total)
    for id in [&t1.id, &t2.id, &t1.id, &t3.id, &t1.id] {
        library.record_play(id).unwrap();
    }

    let stats: serde_json::Value = http
        .get(format!("{base}/api/listens/stats?period=all&limit=10"))
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    assert_eq!(stats["total"], 5);
    let top = stats["top_tracks"].as_array().unwrap();
    assert_eq!(top[0]["id"], t1.id);
    assert_eq!(top[0]["count"], 3);
    assert_eq!(stats["top_artists"][0]["name"], "Artiste A");
    assert_eq!(stats["top_artists"][0]["count"], 4);
    assert_eq!(stats["top_albums"][0]["title"], "Album A");
    assert_eq!(stats["top_albums"][0]["count"], 4);

    // période 7 jours : les écoutes du jour sont dedans
    let s7: serde_json::Value = http
        .get(format!("{base}/api/listens/stats?period=7d"))
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    assert_eq!(s7["total"], 5);

    // limit clampé
    let s1: serde_json::Value = http
        .get(format!("{base}/api/listens/stats?period=all&limit=1"))
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    assert_eq!(s1["top_tracks"].as_array().unwrap().len(), 1);

    // sans token configuré -> 400 clair
    let r = http
        .post(format!("{base}/api/listenbrainz/test"))
        .json(&serde_json::json!({}))
        .send()
        .await
        .unwrap();
    assert_eq!(r.status(), 400);
}
