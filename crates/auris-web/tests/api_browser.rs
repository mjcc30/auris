//! Integration tests "Play here": output switch (POST /api/player/output)
//! and binary PCM stream on /ws/audio.

use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};

use auris_core::{BrowserFrame, OutputMode, Source};
use auris_library::Library;
use auris_player::PlayerEngine;
use auris_sources::SourcesManager;
use auris_updater::{Updater, UpdaterConfig};
use auris_web::{AppState, router};
use futures_util::StreamExt;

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
    ws_base: String,
    engine: Arc<PlayerEngine>,
}

async fn spawn() -> Fixture {
    let root = unique_tmp("webbrowser");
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
        current_version: "0.1.0".into(),
        auto_check: false,
        ..Default::default()
    }));
    let state = AppState::new(engine.clone(), library, sources, updater, root);
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    tokio::spawn(async move {
        axum::serve(listener, router(state)).await.unwrap();
    });
    Fixture {
        base: format!("http://{addr}"),
        ws_base: format!("ws://{addr}"),
        engine,
    }
}

#[tokio::test]
async fn bascule_sortie_browser_puis_local() {
    let f = spawn().await;
    let http = reqwest::Client::new();
    assert_eq!(f.engine.state().output_mode, OutputMode::Local);

    let st: serde_json::Value = http
        .post(format!("{}/api/player/output", f.base))
        .json(&serde_json::json!({ "mode": "browser" }))
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    assert_eq!(st["output_mode"], "browser");

    // the engine reflects the change (async command)
    let mut ok = false;
    for _ in 0..40 {
        if f.engine.state().output_mode == OutputMode::Browser {
            ok = true;
            break;
        }
        tokio::time::sleep(std::time::Duration::from_millis(50)).await;
    }
    assert!(ok);

    let st: serde_json::Value = http
        .post(format!("{}/api/player/output", f.base))
        .json(&serde_json::json!({ "mode": "local" }))
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    assert_eq!(st["output_mode"], "local");

    // invalid mode -> 400
    let r = http
        .post(format!("{}/api/player/output", f.base))
        .json(&serde_json::json!({ "mode": "mars" }))
        .send()
        .await
        .unwrap();
    // 400/422 depending on the rejection layer (axum JSON validation = 422)
    assert!(r.status() == 400 || r.status() == 422);
}

#[tokio::test]
async fn ws_audio_recoit_spec_puis_pcm_binaire() {
    let f = spawn().await;
    let (mut ws, _resp) = tokio_tungstenite::connect_async(format!("{}/ws/audio", f.ws_base))
        .await
        .unwrap();

    // 1st frame: hello audio_mode
    let msg = tokio::time::timeout(std::time::Duration::from_secs(2), ws.next())
        .await
        .unwrap()
        .unwrap()
        .unwrap();
    let txt = msg.to_text().unwrap();
    let hello: serde_json::Value = serde_json::from_str(txt).unwrap();
    assert_eq!(hello["type"], "audio_mode");
    assert_eq!(hello["mode"], "local");

    // frame injection on the engine side
    f.engine
        .browser_tx
        .send(BrowserFrame::Spec {
            rate: 48000,
            channels: 2,
        })
        .unwrap();
    let samples: Arc<[f32]> = vec![0.5f32, -0.25, 1.0, -1.0].into();
    f.engine
        .browser_tx
        .send(BrowserFrame::Pcm(samples.clone()))
        .unwrap();

    // spec frame (JSON text)
    let msg = tokio::time::timeout(std::time::Duration::from_secs(2), ws.next())
        .await
        .unwrap()
        .unwrap()
        .unwrap();
    let spec: serde_json::Value = serde_json::from_str(msg.to_text().unwrap()).unwrap();
    assert_eq!(spec["type"], "audio_spec");
    assert_eq!(spec["sample_rate"], 48000);
    assert_eq!(spec["channels"], 2);

    // PCM frame (binary, f32 LE)
    let msg = tokio::time::timeout(std::time::Duration::from_secs(2), ws.next())
        .await
        .unwrap()
        .unwrap()
        .unwrap();
    let bytes = msg.into_data();
    assert_eq!(bytes.len(), 16);
    let (chunks, _) = bytes.as_chunks::<4>();
    let got: Vec<f32> = chunks.iter().map(|c| f32::from_le_bytes(*c)).collect();
    assert_eq!(got, samples.to_vec());

    ws.close(None).await.ok();
}

async fn clients(http: &reqwest::Client, base: &str) -> serde_json::Value {
    http.get(format!("{base}/api/player/clients"))
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap()
}

/// Waits until the device list has `n` entries (registration runs after the upgrade).
async fn wait_clients(http: &reqwest::Client, base: &str, n: usize) -> serde_json::Value {
    let mut c = serde_json::Value::Null;
    for _ in 0..40 {
        c = clients(http, base).await;
        if c["clients"].as_array().map(|a| a.len()) == Some(n) {
            break;
        }
        tokio::time::sleep(std::time::Duration::from_millis(50)).await;
    }
    c
}

#[tokio::test]
async fn appareils_ouverts_listes_et_cible_de_jouer_ici_668() {
    let f = spawn().await;
    let http = reqwest::Client::new();
    let (ws_a, _) = tokio_tungstenite::connect_async(format!(
        "{}/ws?client=tab-a&name=Chrome%20%C2%B7%20Windows",
        f.ws_base
    ))
    .await
    .unwrap();
    let (_ws_b, _) =
        tokio_tungstenite::connect_async(format!("{}/ws?client=tab-b&name=iPad", f.ws_base))
            .await
            .unwrap();
    // a UI without an id (older page) is not a device
    let (_ws_anon, _) = tokio_tungstenite::connect_async(format!("{}/ws", f.ws_base))
        .await
        .unwrap();

    let c = wait_clients(&http, &f.base, 2).await;
    let list = c["clients"].as_array().unwrap();
    assert_eq!(list.len(), 2, "{c}");
    assert!(list.contains(&serde_json::json!({ "id": "tab-a", "name": "Chrome · Windows" })));
    assert!(list.contains(&serde_json::json!({ "id": "tab-b", "name": "iPad" })));
    assert!(c["target"].is_null());

    // "Play on" the iPad: the browser output now targets tab-b
    let st: serde_json::Value = http
        .post(format!("{}/api/player/output", f.base))
        .json(&serde_json::json!({ "mode": "browser", "client": "tab-b" }))
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    assert_eq!(st["output_mode"], "browser");
    assert_eq!(clients(&http, &f.base).await["target"], "tab-b");

    // an id that is not a plain token is refused
    let r = http
        .post(format!("{}/api/player/output", f.base))
        .json(&serde_json::json!({ "mode": "browser", "client": "x".repeat(65) }))
        .send()
        .await
        .unwrap();
    assert_eq!(r.status(), 400);
    assert_eq!(clients(&http, &f.base).await["target"], "tab-b");

    // back to the server's DAC: no target any more
    http.post(format!("{}/api/player/output", f.base))
        .json(&serde_json::json!({ "mode": "local" }))
        .send()
        .await
        .unwrap();
    assert!(clients(&http, &f.base).await["target"].is_null());

    // a closed tab leaves the list
    drop(ws_a);
    let c = wait_clients(&http, &f.base, 1).await;
    assert_eq!(c["clients"][0]["id"], "tab-b", "{c}");
}

/// Next binary frame within 300 ms, skipping text frames.
async fn next_pcm(
    ws: &mut tokio_tungstenite::WebSocketStream<
        tokio_tungstenite::MaybeTlsStream<tokio::net::TcpStream>,
    >,
) -> Option<Vec<u8>> {
    let deadline = tokio::time::Instant::now() + std::time::Duration::from_millis(300);
    loop {
        let msg = tokio::time::timeout_at(deadline, ws.next())
            .await
            .ok()??
            .ok()?;
        if msg.is_binary() {
            return Some(msg.into_data().to_vec());
        }
    }
}

#[tokio::test]
async fn ws_audio_ne_joue_que_sur_l_appareil_cible_668() {
    let f = spawn().await;
    let http = reqwest::Client::new();
    let (mut tab_a, _) =
        tokio_tungstenite::connect_async(format!("{}/ws/audio?client=tab-a", f.ws_base))
            .await
            .unwrap();
    let samples: Arc<[f32]> = vec![0.5f32, -0.25].into();
    let output = |client: &str| {
        http.post(format!("{}/api/player/output", f.base))
            .json(&serde_json::json!({ "mode": "browser", "client": client }))
            .send()
    };

    output("tab-b").await.unwrap();
    f.engine
        .browser_tx
        .send(BrowserFrame::Pcm(samples.clone()))
        .unwrap();
    assert!(
        next_pcm(&mut tab_a).await.is_none(),
        "tab-a must stay silent"
    );

    output("tab-a").await.unwrap();
    f.engine
        .browser_tx
        .send(BrowserFrame::Pcm(samples.clone()))
        .unwrap();
    assert_eq!(next_pcm(&mut tab_a).await.map(|b| b.len()), Some(8));
}

/// Whether an `audio_flush` message comes within 300 ms.
async fn flushed(
    ws: &mut tokio_tungstenite::WebSocketStream<
        tokio_tungstenite::MaybeTlsStream<tokio::net::TcpStream>,
    >,
) -> bool {
    let deadline = tokio::time::Instant::now() + std::time::Duration::from_millis(300);
    while let Ok(Some(Ok(msg))) = tokio::time::timeout_at(deadline, ws.next()).await {
        if msg.to_text().ok() == Some(r#"{"type":"audio_flush"}"#) {
            return true;
        }
    }
    false
}

#[tokio::test]
async fn only_the_playing_device_is_told_to_drop_its_sound_1061() {
    let f = spawn().await;
    let http = reqwest::Client::new();
    let mut tabs = Vec::new();
    for id in ["tab-a", "tab-b"] {
        let url = format!("{}/ws/audio?client={id}", f.ws_base);
        tabs.push(tokio_tungstenite::connect_async(url).await.unwrap().0);
    }
    http.post(format!("{}/api/player/output", f.base))
        .json(&serde_json::json!({ "mode": "browser", "client": "tab-b" }))
        .send()
        .await
        .unwrap();
    // the subscription runs just after the upgrade: its hello tells it is there
    for ws in &mut tabs {
        ws.next().await.unwrap().unwrap();
    }
    f.engine.browser_tx.send(BrowserFrame::Flush).unwrap();
    assert!(!flushed(&mut tabs[0]).await, "tab-a does not play");
    assert!(flushed(&mut tabs[1]).await, "tab-b plays");
}
