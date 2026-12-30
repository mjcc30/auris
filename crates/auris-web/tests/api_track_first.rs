//! Integration tests: "track first" workflow (#106) — mass add to the
//! queue (`POST /api/queue/append`), playlist reordering
//! (`PATCH /api/playlists/{id}` with `track_ids`) and add by URI
//! (`POST /api/playlists/{id}/add`).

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

fn make_track(uri: &str, artist: &str, title: &str) -> Track {
    let mut t = Track::new(format!("src://local1/{uri}"), "local1".into());
    t.artist = artist.into();
    t.album_artist = artist.into();
    t.album = format!("Album de {artist}");
    t.title = title.into();
    t.genre = Some("rock".into());
    t.duration_secs = Some(60.0);
    t.finalize_keys();
    t
}

async fn spawn_server() -> (String, Arc<Library>) {
    let root = unique_tmp("trackfirst");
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

/// `rules` in a PATCH: an object replaces the rules, absent keeps them, `null`
/// makes the playlist a normal one again (#1110).
#[tokio::test]
async fn a_smart_playlist_goes_back_to_a_normal_one_1110() {
    let (base, library) = spawn_server().await;
    let t1 = make_track("a/1.wav", "Artist A", "One");
    let t2 = make_track("b/2.wav", "Artist B", "Two");
    library.upsert_track(&t1).unwrap();
    library.upsert_track(&t2).unwrap();
    let by = |artist: &str| {
        serde_json::json!({
            "match_all": true,
            "rules": [{ "field": "artist", "op": "eq", "value": artist }],
        })
    };
    let rules: auris_core::SmartRules = serde_json::from_value(by("Artist A")).unwrap();
    let pid = library.create_smart_playlist("Smart", rules).unwrap().id;

    // What a client reads after the PATCH, not only what the PATCH answers.
    let patch = async |body: serde_json::Value| -> serde_json::Value {
        let http = reqwest::Client::new();
        let url = format!("{base}/api/playlists/{pid}");
        let r = http.patch(&url).json(&body).send().await.unwrap();
        assert_eq!(r.status(), 200, "{body}");
        http.get(&url).send().await.unwrap().json().await.unwrap()
    };
    let songs = |d: &serde_json::Value| -> Vec<String> {
        let tracks = d["tracks"].as_array().unwrap().iter();
        tracks
            .map(|t| t["id"].as_str().unwrap().to_string())
            .collect()
    };

    let d = patch(serde_json::json!({ "rules": by("Artist B") })).await;
    assert_eq!(d["playlist"]["rules"], by("Artist B"));
    assert_eq!(songs(&d), [t2.id.as_str()]);

    let d = patch(serde_json::json!({ "name": "Renamed" })).await;
    assert_eq!(d["playlist"]["name"], "Renamed");
    assert_eq!(d["playlist"]["rules"], by("Artist B"));

    // The songs found by the rules leave with them.
    let d = patch(serde_json::json!({ "rules": null })).await;
    assert!(d["playlist"].get("rules").is_none(), "{d}");
    assert!(songs(&d).is_empty(), "{d}");

    // The same request can name the songs to keep.
    patch(serde_json::json!({ "rules": by("Artist A") })).await;
    let d = patch(serde_json::json!({ "rules": null, "track_ids": [t1.id] })).await;
    assert!(d["playlist"].get("rules").is_none(), "{d}");
    assert_eq!(songs(&d), [t1.id.as_str()]);
}

#[tokio::test]
async fn queue_append_playlist_reorder_et_add_par_uri() {
    let (base, library) = spawn_server().await;
    let http = reqwest::Client::new();

    let t1 = make_track("a/1.wav", "Artiste A", "Morceau 1");
    let t2 = make_track("a/2.wav", "Artiste A", "Morceau 2");
    library.upsert_track(&t1).unwrap();
    library.upsert_track(&t2).unwrap();

    // 1. mass add to the queue (an empty URI is ignored)
    let r: serde_json::Value = http
        .post(format!("{base}/api/queue/append"))
        .json(&serde_json::json!({ "uris": ["src://local1/a/1.wav", "", "src://local1/a/2.wav"] }))
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    assert_eq!(r["added"], 2);
    assert_eq!(r["state"]["queue"].as_array().unwrap().len(), 2);

    let q: Vec<serde_json::Value> = http
        .get(format!("{base}/api/queue"))
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    assert_eq!(q.len(), 2);
    assert_eq!(q[0]["id"], t1.id);

    // 2. playlist created by IDs, then reordered by PATCH track_ids
    let pl: serde_json::Value = http
        .post(format!("{base}/api/playlists"))
        .json(&serde_json::json!({ "name": "Ma liste", "track_ids": [t1.id, t2.id] }))
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    let pid = pl["id"].as_str().unwrap().to_string();

    let pl2: serde_json::Value = http
        .patch(format!("{base}/api/playlists/{pid}"))
        .json(&serde_json::json!({ "track_ids": [t2.id, t1.id] }))
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    assert_eq!(
        pl2["track_ids"]
            .as_array()
            .unwrap()
            .iter()
            .map(|v| v.as_str().unwrap().to_string())
            .collect::<Vec<_>>(),
        vec![t2.id.clone(), t1.id.clone()]
    );

    // playback reflects the new order
    let detail: serde_json::Value = http
        .get(format!("{base}/api/playlists/{pid}"))
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    let order: Vec<String> = detail["tracks"]
        .as_array()
        .unwrap()
        .iter()
        .map(|t| t["id"].as_str().unwrap().to_string())
        .collect();
    assert_eq!(order, vec![t2.id.clone(), t1.id.clone()]);

    // 3. add by URI (out-of-scan track -> created + upserted)
    let add: serde_json::Value = http
        .post(format!("{base}/api/playlists/{pid}/add"))
        .json(&serde_json::json!({ "uri": "src://local1/b/3.wav" }))
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    assert_eq!(add["added"], 1);
    assert!(library.get_by_uri("src://local1/b/3.wav").is_some());

    // 4. mix from a track: the other track of the same artist is offered
    let mix: serde_json::Value = http
        .post(format!("{base}/api/mix"))
        .json(&serde_json::json!({ "kind": "track", "id": t1.id, "limit": 10 }))
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    let ids: Vec<String> = mix["tracks"]
        .as_array()
        .unwrap()
        .iter()
        .map(|t| t["id"].as_str().unwrap().to_string())
        .collect();
    assert!(ids.contains(&t2.id), "mix = {ids:?}");
}
