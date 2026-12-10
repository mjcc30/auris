//! Integration test of the web API: starts the axum router on an
//! ephemeral port and exposes the REST endpoints (state, sources, browse, scan,
//! library, player, system, embedded UI).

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
    let root = unique_tmp("webapi");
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
async fn api_rest_complet() {
    let (base, root, src) = spawn_server().await;
    let http = reqwest::Client::new();

    // embedded UI
    let html = http
        .get(format!("{base}/"))
        .send()
        .await
        .unwrap()
        .text()
        .await
        .unwrap();
    assert!(html.contains("id=\"root\""), "index UI embarquee: {html}");

    // initial state
    let st: serde_json::Value = http
        .get(format!("{base}/api/state"))
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    assert_eq!(st["status"], "stopped");
    assert_eq!(st["volume"], 80);

    // system info
    let info: serde_json::Value = http
        .get(format!("{base}/api/system/info"))
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    assert_eq!(info["name"], "Auris");
    assert_eq!(info["source_count"], 1);

    // sources: list + add
    let srcs: serde_json::Value = http
        .get(format!("{base}/api/sources"))
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    assert_eq!(srcs.as_array().unwrap().len(), 1);
    let added: serde_json::Value = http
        .post(format!("{base}/api/sources"))
        .json(&serde_json::json!({"id":"musique2","name":"Musique 2","enabled":true,"kind":"local","path":root.join("music").to_str().unwrap()}))
        .send().await.unwrap()
        .json().await.unwrap();
    assert_eq!(added["id"], "musique2");
    let srcs: serde_json::Value = http
        .get(format!("{base}/api/sources"))
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    assert_eq!(srcs.as_array().unwrap().len(), 2);

    // browse the source root
    let entries: serde_json::Value = http
        .get(format!("{base}/api/browse"))
        .query(&[("uri", format!("src://{}/", src.id))])
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    let arr = entries.as_array().unwrap();
    assert_eq!(arr.len(), 1);
    assert_eq!(arr[0]["name"], "t1.wav");
    assert_eq!(arr[0]["is_audio"], true);

    // scan + library
    http.post(format!("{base}/api/library/scan"))
        .json(&serde_json::json!({"source_id": src.id}))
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
    let tracks: serde_json::Value = http
        .get(format!("{base}/api/library/tracks"))
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    assert_eq!(tracks.as_array().unwrap().len(), 1);
    assert_eq!(tracks[0]["format"]["kind"], "pcm");
    let found: serde_json::Value = http
        .get(format!("{base}/api/library/search"))
        .query(&[("q", "t1")])
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    assert_eq!(found["tracks"]["total"], 1);
    assert_eq!(found["tracks"]["items"].as_array().unwrap().len(), 1);
    let albums: serde_json::Value = http
        .get(format!("{base}/api/library/albums"))
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    assert_eq!(albums.as_array().unwrap().len(), 1);

    // player: volume / repeat / shuffle / mute (no playback: no DAC in CI)
    let st: serde_json::Value = http
        .post(format!("{base}/api/player/volume"))
        .json(&serde_json::json!({"volume": 30}))
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    assert_eq!(st["volume"], 30);
    let st: serde_json::Value = http
        .post(format!("{base}/api/player/repeat"))
        .json(&serde_json::json!({"mode": "all"}))
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    assert_eq!(st["repeat"], "all");
    let st: serde_json::Value = http
        .post(format!("{base}/api/player/shuffle"))
        .json(&serde_json::json!({"enabled": true}))
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    assert_eq!(st["shuffle"], true);
    let st: serde_json::Value = http
        .post(format!("{base}/api/player/mute"))
        .json(&serde_json::json!({"muted": true}))
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    assert_eq!(st["muted"], true);
    // seek without playback -> 200 (no-op)
    http.post(format!("{base}/api/player/seek"))
        .json(&serde_json::json!({"secs": 1.0}))
        .send()
        .await
        .unwrap()
        .error_for_status()
        .unwrap();

    // audio devices (list, may be empty in CI)
    let devs = http
        .get(format!("{base}/api/audio/devices"))
        .send()
        .await
        .unwrap();
    assert!(devs.status().is_success());
    let devs: serde_json::Value = devs.json().await.unwrap();
    assert!(devs.is_array());

    // queue + player commands (asynchronous -> we poll the state)
    let tid = tracks[0]["id"].as_str().unwrap().to_string();
    http.post(format!("{base}/api/player/play"))
        .json(&serde_json::json!({"queue": tracks, "index": 0}))
        .send()
        .await
        .unwrap()
        .error_for_status()
        .unwrap();
    let mut qlen = 0usize;
    for _ in 0..1200 {
        let q: serde_json::Value = http
            .get(format!("{base}/api/queue"))
            .send()
            .await
            .unwrap()
            .json()
            .await
            .unwrap();
        qlen = q.as_array().map(|a| a.len()).unwrap_or(0);
        if qlen == 1 {
            break;
        }
        tokio::time::sleep(std::time::Duration::from_millis(50)).await;
    }
    assert_eq!(qlen, 1, "la queue doit contenir le titre");
    for ep in ["stop", "pause", "resume", "next", "prev"] {
        http.post(format!("{base}/api/player/{ep}"))
            .send()
            .await
            .unwrap()
            .error_for_status()
            .unwrap();
    }
    // playback by track_id (without a DAC in CI playback fails but the POST answers 200)
    http.post(format!("{base}/api/player/play"))
        .json(&serde_json::json!({"track_id": tid}))
        .send()
        .await
        .unwrap()
        .error_for_status()
        .unwrap();
    // unknown track_id -> 400 with JSON error
    let r = http
        .post(format!("{base}/api/player/play"))
        .json(&serde_json::json!({"track_id": "inconnu"}))
        .send()
        .await
        .unwrap();
    assert!(r.status().is_client_error());
    // clear queue
    http.post(format!("{base}/api/queue/clear"))
        .send()
        .await
        .unwrap()
        .error_for_status()
        .unwrap();
    // device selection (null = default)
    http.post(format!("{base}/api/audio/device"))
        .json(&serde_json::json!({"name": null}))
        .send()
        .await
        .unwrap()
        .error_for_status()
        .unwrap();
    // unknown cover -> 204 No Content (no console noise, #372)
    let r = http
        .get(format!("{base}/api/library/cover/inconnu"))
        .send()
        .await
        .unwrap();
    assert_eq!(r.status().as_u16(), 204);

    // update: no published release -> clean JSON error (400), no panic
    let r = http
        .get(format!("{base}/api/system/update"))
        .send()
        .await
        .unwrap();
    assert!(r.status().is_client_error() || r.status().is_success());

    // clean error on invalid URI
    let r = http
        .get(format!("{base}/api/browse"))
        .query(&[("uri", "nimportequoi")])
        .send()
        .await
        .unwrap();
    assert!(r.status().is_client_error());
    let body: serde_json::Value = r.json().await.unwrap();
    assert!(body["error"].is_string());

    let _ = std::fs::remove_dir_all(&root);
}

#[tokio::test]
async fn api_queue_move_reordonne() {
    let (base, root, src) = spawn_server().await;
    let http = reqwest::Client::new();
    // a second file so the queue can hold 2 tracks
    write_test_wav(&root.join("music").join("t2.wav"), 2);
    http.post(format!("{base}/api/library/scan"))
        .json(&serde_json::json!({"source_id": src.id}))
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
    let tracks: serde_json::Value = http
        .get(format!("{base}/api/library/tracks"))
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    let arr = tracks.as_array().unwrap();
    assert!(arr.len() >= 2, "il faut au moins 2 titres scannés");
    let id0 = arr[0]["id"].as_str().unwrap().to_string();
    let id1 = arr[1]["id"].as_str().unwrap().to_string();
    http.post(format!("{base}/api/player/play"))
        .json(&serde_json::json!({"queue": [arr[0], arr[1]], "index": 0}))
        .send()
        .await
        .unwrap()
        .error_for_status()
        .unwrap();
    // the queue fills asynchronously -> poll
    let mut q: serde_json::Value = serde_json::json!([]);
    for _ in 0..1200 {
        q = http
            .get(format!("{base}/api/queue"))
            .send()
            .await
            .unwrap()
            .json()
            .await
            .unwrap();
        if q.as_array().map(|a| a.len()).unwrap_or(0) == 2 {
            break;
        }
        tokio::time::sleep(std::time::Duration::from_millis(50)).await;
    }
    assert_eq!(q[0]["id"], id0);
    assert_eq!(q[1]["id"], id1);

    // move 0 -> 1 : order swapped, queue_index follows the current track
    http.post(format!("{base}/api/queue/move"))
        .json(&serde_json::json!({"from": 0, "to": 1}))
        .send()
        .await
        .unwrap()
        .error_for_status()
        .unwrap();
    let mut q2: serde_json::Value = serde_json::json!([]);
    for _ in 0..1200 {
        q2 = http
            .get(format!("{base}/api/queue"))
            .send()
            .await
            .unwrap()
            .json()
            .await
            .unwrap();
        if q2[0]["id"] == id1 {
            break;
        }
        tokio::time::sleep(std::time::Duration::from_millis(50)).await;
    }
    assert_eq!(
        q2[0]["id"], id1,
        "move 0->1 : le déplacé passe en seconde position"
    );
    assert_eq!(q2[1]["id"], id0);
    // la commande est asynchrone : on sonde /api/state
    let mut qi = -1;
    for _ in 0..1200 {
        let st: serde_json::Value = http
            .get(format!("{base}/api/state"))
            .send()
            .await
            .unwrap()
            .json()
            .await
            .unwrap();
        qi = st["queue_index"].as_i64().unwrap_or(-1);
        if qi == 1 {
            break;
        }
        tokio::time::sleep(std::time::Duration::from_millis(50)).await;
    }
    assert_eq!(qi, 1, "la piste courante suit le déplacement");

    // out-of-bounds -> 400 with JSON error
    let r = http
        .post(format!("{base}/api/queue/move"))
        .json(&serde_json::json!({"from": 0, "to": 99}))
        .send()
        .await
        .unwrap();
    assert!(r.status().is_client_error());
    let body: serde_json::Value = r.json().await.unwrap();
    assert!(body["error"].is_string());

    // move 1 -> 0 restores the original order
    http.post(format!("{base}/api/queue/move"))
        .json(&serde_json::json!({"from": 1, "to": 0}))
        .send()
        .await
        .unwrap()
        .error_for_status()
        .unwrap();
    let mut q3: serde_json::Value = serde_json::json!([]);
    for _ in 0..1200 {
        q3 = http
            .get(format!("{base}/api/queue"))
            .send()
            .await
            .unwrap()
            .json()
            .await
            .unwrap();
        if q3[0]["id"] == id0 {
            break;
        }
        tokio::time::sleep(std::time::Duration::from_millis(50)).await;
    }
    assert_eq!(q3[0]["id"], id0, "move 1->0 : ordre initial restauré");

    let _ = std::fs::remove_dir_all(&root);
}
