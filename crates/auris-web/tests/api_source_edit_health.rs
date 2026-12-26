//! #314 — editing a source must invalidate its last health probe and
//! trigger a fresh one: the badge must not keep showing the stale "HS"
//! recorded for the previous (wrong) address.

use std::sync::Arc;

use auris_core::Source;
use auris_library::Library;
use auris_player::PlayerEngine;
use auris_sources::SourcesManager;
use auris_updater::{Updater, UpdaterConfig};
use auris_web::{AppState, router};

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

fn unique_tmp(tag: &str) -> std::path::PathBuf {
    use std::sync::atomic::{AtomicU64, Ordering};
    static SEQ: AtomicU64 = AtomicU64::new(0);
    let n = SEQ.fetch_add(1, Ordering::Relaxed);
    let nanos = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap()
        .as_nanos();
    std::env::temp_dir().join(format!("auris-{tag}-{}-{nanos}-{n}", std::process::id()))
}

async fn spawn_server() -> (String, std::path::PathBuf, Source) {
    let root = unique_tmp("edithealth");
    let music = root.join("music");
    std::fs::create_dir_all(&music).unwrap();
    write_test_wav(&music.join("t1.wav"), 2);

    let src = Source::new_local("local1", music.to_str().unwrap());
    let sources = Arc::new(SourcesManager::new(vec![src.clone()]).unwrap());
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
    let state = AppState::new(engine, library, sources, updater, root.clone());
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    tokio::spawn(async move {
        axum::serve(listener, router(state)).await.unwrap();
    });
    (format!("http://{addr}"), root, src)
}

#[tokio::test]
async fn scanning_a_source_without_files_is_a_bad_request_463() {
    let (base, root, _) = spawn_server().await;
    let http = reqwest::Client::new();
    let radio = Source::new_radio("FIP", "http://radio.invalid/live");
    let added = http.post(format!("{base}/api/sources")).json(&radio);
    assert!(added.send().await.unwrap().status().is_success());

    for id in [radio.id.as_str(), "nope"] {
        let body = serde_json::json!({ "source_id": id });
        let scan = http.post(format!("{base}/api/library/scan")).json(&body);
        assert_eq!(scan.send().await.unwrap().status(), 400, "{id}");
    }
    let _ = std::fs::remove_dir_all(&root);
}

#[tokio::test]
async fn edit_source_invalide_la_sonde_et_la_relance() {
    let (base, root, src) = spawn_server().await;
    let id = src.id.clone();
    let http = reqwest::Client::new();

    // initial probe: the local source is healthy
    let h: serde_json::Value = http
        .post(format!("{base}/api/sources/{id}/probe"))
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    assert_eq!(h["ok"], true, "sonde initiale OK attendue");

    // edit the source: point it at an existing but empty directory
    let list: Vec<serde_json::Value> = http
        .get(format!("{base}/api/sources"))
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    let mut s0 = list
        .into_iter()
        .find(|s| s["id"] == id)
        .expect("source dans la liste");
    let empty = root.join("empty");
    std::fs::create_dir_all(&empty).unwrap();
    s0["path"] = empty.to_str().unwrap().into();
    http.put(format!("{base}/api/sources/{id}"))
        .json(&s0)
        .send()
        .await
        .unwrap()
        .error_for_status()
        .unwrap();

    // the probe must be re-run: poll until the health record reflects the new root
    // (before the fix, the stale record with bytes_read survives the edit)
    let mut refreshed = false;
    for _ in 0..50 {
        let hl: Vec<serde_json::Value> = http
            .get(format!("{base}/api/sources/health"))
            .send()
            .await
            .unwrap()
            .json()
            .await
            .unwrap();
        if let Some(h) = hl.iter().find(|x| x["source_id"] == id) {
            // re-probed against the new (empty) root: bytes_read is now null
            if h["bytes_read"].is_null() {
                refreshed = true;
                break;
            }
        }
        tokio::time::sleep(std::time::Duration::from_millis(200)).await;
    }
    assert!(
        refreshed,
        "après édition, la sonde doit être relancée (le badge doit refléter la nouvelle adresse)"
    );

    let _ = std::fs::remove_dir_all(&root);
}
