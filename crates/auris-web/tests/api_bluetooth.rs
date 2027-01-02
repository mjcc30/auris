//! Integration tests: Bluetooth output API (/api/bluetooth/*) — #34.
//!
//! The hub is pinned to a non-existent binary (`/nonexistent/bluetoothctl`)
//! so the tests are deterministic on any host: management is "unavailable"
//! (as on Windows, where pairing lives in the OS settings) while output
//! selection still maps a MAC to a cpal `bluez_output.*` device.

use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};

use auris_core::{AudioDeviceInfo, OutputMode, Source};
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

fn fake_device(name: &str, is_default: bool) -> AudioDeviceInfo {
    AudioDeviceInfo {
        name: name.to_string(),
        is_default,
        sample_rates: vec![44100, 48000],
        supports_i24: false,
        supports_f32: true,
        max_channels: 2,
        is_bluetooth: auris_core::looks_like_bluetooth(name),
    }
}

type Captured = Arc<Mutex<Vec<(Option<String>, OutputMode)>>>;

async fn spawn_server() -> (String, Captured) {
    let root = unique_tmp("bt");
    std::fs::create_dir_all(root.join("music")).unwrap();
    let src = Source::new_local("local1", root.join("music").to_str().unwrap());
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
    let mut state = AppState::new(engine, library, sources, updater, root.clone());

    let devices = vec![
        fake_device("bluez_output.58_4C_9A_01_02_03.a2dp_sink", false),
        fake_device("Haut-parleurs (Realtek)", true),
    ];
    state.device_lister = Some(Arc::new(move || devices.clone()));
    // deterministic: no bluetoothctl on the test host
    state.bt = auris_web::bluetooth::BluetoothHub::with_bin("/nonexistent/bluetoothctl");

    let captured: Captured = Arc::new(Mutex::new(Vec::new()));
    let captured2 = captured.clone();
    state.player_sink = Some(Arc::new(move |dev, mode| {
        captured2.lock().unwrap().push((dev, mode));
    }));

    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    tokio::spawn(async move {
        axum::serve(listener, router(state)).await.unwrap();
    });
    (format!("http://{addr}"), captured)
}

#[tokio::test]
async fn devices_marquent_le_bluetooth_34() {
    let (base, _c) = spawn_server().await;
    let http = reqwest::Client::new();
    let devices: Vec<serde_json::Value> = http
        .get(format!("{base}/api/audio/devices"))
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    let bt = devices
        .iter()
        .find(|d| d["name"].as_str().unwrap().contains("bluez_output"))
        .unwrap();
    assert_eq!(bt["is_bluetooth"], true);
    let hp = devices
        .iter()
        .find(|d| d["name"].as_str().unwrap().contains("Realtek"))
        .unwrap();
    assert_eq!(hp["is_bluetooth"], false);
}

#[tokio::test]
async fn bt_status_sans_bluetoothctl_34() {
    let (base, _c) = spawn_server().await;
    let http = reqwest::Client::new();
    let st: serde_json::Value = http
        .get(format!("{base}/api/bluetooth/status"))
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    assert_eq!(st["available"], false);
    // Windows -> gestion par l'OS ; ailleurs sans bluez -> "none"
    let mgmt = st["management"].as_str().unwrap();
    assert!(mgmt == "os" || mgmt == "none", "{mgmt}");
    // the connected BT sink is still exposed as an audio output
    let outs = st["bt_outputs"].as_array().unwrap();
    assert_eq!(outs.len(), 1);
    assert_eq!(outs[0]["name"], "bluez_output.58_4C_9A_01_02_03.a2dp_sink");
    assert_eq!(outs[0]["mac"], "58:4C:9A:01:02:03");
}

#[tokio::test]
async fn bt_output_mac_valide_selectionne_la_sortie_34() {
    let (base, captured) = spawn_server().await;
    let http = reqwest::Client::new();
    let resp = http
        .post(format!("{base}/api/bluetooth/output"))
        .json(&serde_json::json!({ "mac": "58:4C:9A:01:02:03" }))
        .send()
        .await
        .unwrap();
    assert_eq!(resp.status(), 200);
    let st: serde_json::Value = resp.json().await.unwrap();
    assert_eq!(st["output_mode"], "local");
    let calls = captured.lock().unwrap();
    assert_eq!(calls.len(), 1);
    assert_eq!(
        calls[0].0.as_deref(),
        Some("bluez_output.58_4C_9A_01_02_03.a2dp_sink")
    );
    assert!(matches!(calls[0].1, OutputMode::Local));
}

#[tokio::test]
async fn bt_output_mac_inconnue_400_34() {
    let (base, captured) = spawn_server().await;
    let http = reqwest::Client::new();
    let resp = http
        .post(format!("{base}/api/bluetooth/output"))
        .json(&serde_json::json!({ "mac": "11:22:33:44:55:66" }))
        .send()
        .await
        .unwrap();
    assert_eq!(resp.status(), 400);
    let body: serde_json::Value = resp.json().await.unwrap();
    assert!(
        body["error"]
            .as_str()
            .unwrap()
            .contains("11:22:33:44:55:66")
    );
    assert!(captured.lock().unwrap().is_empty());
}

#[tokio::test]
async fn bt_output_mac_malformee_400_34() {
    let (base, _c) = spawn_server().await;
    let http = reqwest::Client::new();
    let resp = http
        .post(format!("{base}/api/bluetooth/output"))
        .json(&serde_json::json!({ "mac": "pas-une-mac" }))
        .send()
        .await
        .unwrap();
    assert_eq!(resp.status(), 400);
}

#[tokio::test]
async fn bt_connect_sans_bluetoothctl_400_34() {
    let (base, _c) = spawn_server().await;
    let http = reqwest::Client::new();
    // Invalid MAC -> 400 before even spawning bluetoothctl
    let resp = http
        .post(format!("{base}/api/bluetooth/connect"))
        .json(&serde_json::json!({ "mac": "nope" }))
        .send()
        .await
        .unwrap();
    assert_eq!(resp.status(), 400);
    // MAC valide mais binaire absent -> 400 avec message explicite
    let resp = http
        .post(format!("{base}/api/bluetooth/connect"))
        .json(&serde_json::json!({ "mac": "58:4C:9A:01:02:03" }))
        .send()
        .await
        .unwrap();
    assert_eq!(resp.status(), 400);
    let body: serde_json::Value = resp.json().await.unwrap();
    // plain words: what to install, or where pairing is done (#1107)
    let want = if cfg!(target_os = "linux") {
        "install the `bluez` package"
    } else {
        "in the settings of the system"
    };
    let error = body["error"].as_str().unwrap();
    assert!(error.contains(want), "{error}");
}

#[tokio::test]
async fn bt_scan_sans_bluetoothctl_400_34() {
    let (base, _c) = spawn_server().await;
    let http = reqwest::Client::new();
    let resp = http
        .post(format!("{base}/api/bluetooth/scan"))
        .json(&serde_json::json!({ "on": true }))
        .send()
        .await
        .unwrap();
    assert_eq!(resp.status(), 400);
}
