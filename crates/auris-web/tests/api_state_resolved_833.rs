//! #833: the player state exposes the copy actually played for a `spotify:`
//! track (`resolved`), read from the match memory (chosen copy, then search
//! cache) — plain reads, no network. Absent for every other track.

use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};

use auris_core::{MatchOverrides, Result as CoreResult, Source};
use auris_library::Library;
use auris_player::PlayerEngine;
use auris_sources::SourcesManager;
use auris_updater::{Updater, UpdaterConfig};
use auris_web::{AppState, router};

const SPOTIFY_URI: &str = "spotify:track:4cOdK2wGLETKBW3PvgPWqT";

/// In-memory stand-in for the library's `match_overrides` tree.
#[derive(Default)]
struct MemStore(std::sync::Mutex<std::collections::HashMap<String, String>>);

impl MatchOverrides for MemStore {
    fn get(&self, key: &str) -> Option<String> {
        self.0.lock().unwrap().get(key).cloned()
    }
    fn set(&self, key: &str, chosen: &str) -> CoreResult<()> {
        self.0.lock().unwrap().insert(key.into(), chosen.into());
        Ok(())
    }
    fn remove(&self, key: &str) -> CoreResult<bool> {
        Ok(self.0.lock().unwrap().remove(key).is_some())
    }
}

fn unique_tmp(tag: &str) -> std::path::PathBuf {
    static SEQ: AtomicU64 = AtomicU64::new(0);
    let n = SEQ.fetch_add(1, Ordering::Relaxed);
    let nanos = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap()
        .as_nanos();
    std::env::temp_dir().join(format!("auris-{tag}-{}-{nanos}-{n}", std::process::id()))
}

fn write_test_wav(path: &std::path::Path, secs: u32) {
    let rate = 44100u32;
    let frames = rate * secs;
    let data_len = frames * 2 * 2;
    let mut w = Vec::new();
    w.extend_from_slice(b"RIFF");
    w.extend_from_slice(&(36 + data_len).to_le_bytes());
    w.extend_from_slice(b"WAVEfmt ");
    w.extend_from_slice(&16u32.to_le_bytes());
    w.extend_from_slice(&1u16.to_le_bytes());
    w.extend_from_slice(&2u16.to_le_bytes());
    w.extend_from_slice(&rate.to_le_bytes());
    w.extend_from_slice(&(rate * 4).to_le_bytes());
    w.extend_from_slice(&4u16.to_le_bytes());
    w.extend_from_slice(&16u16.to_le_bytes());
    w.extend_from_slice(b"data");
    w.extend_from_slice(&data_len.to_le_bytes());
    for i in 0..frames {
        let v =
            ((i as f32 * 440.0 * 2.0 * std::f32::consts::PI / rate as f32).sin() * 8000.0) as i16;
        w.extend_from_slice(&v.to_le_bytes());
        w.extend_from_slice(&v.to_le_bytes());
    }
    std::fs::write(path, w).unwrap();
}

#[tokio::test]
async fn state_expose_la_copie_resolue_d_un_titre_spotify_833() {
    let root = unique_tmp("resolved");
    let music = root.join("music");
    std::fs::create_dir_all(&music).unwrap();
    write_test_wav(&music.join("morceau.wav"), 30);

    let mut src = Source::new_local("Local Test", music.to_str().unwrap());
    src.id = "local1".into();
    let sources = Arc::new(SourcesManager::new(vec![src.clone()]).unwrap());
    let library = Arc::new(Library::open(&root.join("db"), sources.clone()).unwrap());
    // The match memory answers the resolution: the chosen copy is the
    // scanned WAV, so playing the Spotify link opens a local file and
    // never touches the network. Installed AFTER Library::open, which
    // installs the real sled store.
    let store: Arc<dyn MatchOverrides> = Arc::new(MemStore::default());
    sources.set_match_overrides(&store);

    let engine = PlayerEngine::start(sources.clone(), None, 80, false);
    let updater = Arc::new(Updater::new(UpdaterConfig {
        repo_owner: "mjcc30".into(),
        repo_name: "auris".into(),
        bin_name: "auris".into(),
        current_version: "0.1.0".into(),
        auto_check: false,
        ..Default::default()
    }));
    let state = AppState::new(engine, library, sources, updater, root.clone());
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    tokio::spawn(async move {
        axum::serve(listener, router(state)).await.unwrap();
    });
    let base = format!("http://{addr}");
    let http = reqwest::Client::new();

    // scan the local source
    http.post(format!("{base}/api/library/scan"))
        .json(&serde_json::json!({"source_id": "local1"}))
        .send()
        .await
        .unwrap()
        .error_for_status()
        .unwrap();
    for _ in 0..2400 {
        let st: serde_json::Value = http
            .get(format!("{base}/api/library/scan/status"))
            .send()
            .await
            .unwrap()
            .json()
            .await
            .unwrap();
        if st["running"] == false {
            break;
        }
        tokio::time::sleep(std::time::Duration::from_millis(50)).await;
    }
    let tracks: Vec<serde_json::Value> = http
        .get(format!("{base}/api/library/tracks"))
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    assert_eq!(tracks.len(), 1);
    let wav_uri = tracks[0]["uri"].as_str().unwrap().to_string();

    // nothing playing: no `resolved` key at all
    let st: serde_json::Value = http
        .get(format!("{base}/api/state"))
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    assert!(st.get("resolved").is_none(), "resolved absent sans piste");

    // the user chose the local WAV as the copy of the Spotify track
    store.set(SPOTIFY_URI, &wav_uri).unwrap();

    // play the Spotify link: the match memory gives the local WAV
    http.post(format!("{base}/api/player/play"))
        .json(&serde_json::json!({
            "uri": SPOTIFY_URI,
            "title": "Never Gonna Give You Up"
        }))
        .send()
        .await
        .unwrap()
        .error_for_status()
        .unwrap();

    // wait until the Spotify track is the current one
    let mut st = serde_json::Value::Null;
    for _ in 0..200 {
        st = http
            .get(format!("{base}/api/state"))
            .send()
            .await
            .unwrap()
            .json()
            .await
            .unwrap();
        if st["current"]["uri"].as_str() == Some(SPOTIFY_URI) {
            break;
        }
        tokio::time::sleep(std::time::Duration::from_millis(50)).await;
    }
    assert_eq!(st["current"]["uri"].as_str(), Some(SPOTIFY_URI));

    // the resolved copy is exposed, from the match memory
    let r = &st["resolved"];
    assert_eq!(r["uri"].as_str(), Some(wav_uri.as_str()));
    assert_eq!(r["source_id"].as_str(), Some("local1"));
    assert_eq!(r["source_name"].as_str(), Some("Local Test"));
    assert_eq!(r["origin"].as_str(), Some("chosen"));

    // a non-Spotify current track carries no `resolved` key
    http.post(format!("{base}/api/player/play"))
        .json(&serde_json::json!({"uri": wav_uri}))
        .send()
        .await
        .unwrap()
        .error_for_status()
        .unwrap();
    let mut st2 = serde_json::Value::Null;
    for _ in 0..200 {
        st2 = http
            .get(format!("{base}/api/state"))
            .send()
            .await
            .unwrap()
            .json()
            .await
            .unwrap();
        if st2["current"]["uri"].as_str() == Some(wav_uri.as_str()) {
            break;
        }
        tokio::time::sleep(std::time::Duration::from_millis(50)).await;
    }
    assert_eq!(st2["current"]["uri"].as_str(), Some(wav_uri.as_str()));
    assert!(
        st2.get("resolved").is_none(),
        "resolved absent pour une piste non Spotify"
    );
}
