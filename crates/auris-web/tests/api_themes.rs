//! Integration tests: community theme catalog + core modules (#155) —
//! `GET /api/themes/catalog` (injected fetch, disk cache),
//! `POST /api/themes/{id}/install-from-catalog` (zip pack, sha256, install +
//! activate), `GET /api/packs/theme-asset/{file}` and
//! `PUT /api/settings/modules` (validate + persist) against a spawned router.

use std::collections::HashMap;
use std::io::Write;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::Arc;

use auris_core::Source;
use auris_library::Library;
use auris_player::PlayerEngine;
use auris_plugins::catalog::HttpFetch;
use auris_sources::SourcesManager;
use auris_updater::{Updater, UpdaterConfig};
use auris_web::{router, AppState};
use sha2::{Digest, Sha256};

fn unique_tmp(tag: &str) -> std::path::PathBuf {
    static SEQ: AtomicU64 = AtomicU64::new(0);
    let n = SEQ.fetch_add(1, Ordering::Relaxed);
    let nanos = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap()
        .as_nanos();
    std::env::temp_dir().join(format!("auris-{tag}-{}-{nanos}-{n}", std::process::id()))
}

fn make_zip(members: &[(&str, &[u8])]) -> Vec<u8> {
    let mut w = zip::ZipWriter::new(std::io::Cursor::new(Vec::new()));
    for (name, content) in members {
        let opts: zip::write::FileOptions<'_, '_, ()> = zip::write::FileOptions::default();
        w.start_file(*name, opts).unwrap();
        w.write_all(content).unwrap();
    }
    w.finish().unwrap().into_inner()
}

fn hex(bytes: &[u8]) -> String {
    Sha256::digest(bytes)
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect()
}

/// Spawns the router with an in-memory HTTP fetch serving a theme registry
/// `index.json` + one zip theme pack (css + settings schema + preview).
/// Returns (base_url, data_dir, persisted_settings).
async fn spawn_server() -> (
    String,
    std::path::PathBuf,
    Arc<std::sync::RwLock<Option<auris_core::Settings>>>,
) {
    let root = unique_tmp("themes");
    std::fs::create_dir_all(&root).unwrap();

    let css = b":root { --accent: #FF4081; }";
    let schema = br##"{"id": "demo", "name": "Demo", "settings": [{"key": "accent", "label": "Accent", "type": "color", "default": "#FF4081"}]}"##;
    let png = b"\x89PNG fake";
    let asset = make_zip(&[
        ("demo.css", &css[..]),
        ("demo.json", &schema[..]),
        ("demo.png", &png[..]),
    ]);
    let sha = hex(&asset);
    let index = format!(
        r#"{{"version": 1, "updated_at": "2026-12-08T00:00:00Z", "themes": [{{"id": "demo", "name": "Démo", "version": "1.0.0", "authors": ["Alice"], "license": "MIT", "description": "Thème de démo", "preview_url": "https://themes.example.com/demo.png", "asset_url": "https://themes.example.com/demo.zip", "sha256": "{sha}"}}]}}"#
    );

    let mut files: HashMap<String, Vec<u8>> = HashMap::new();
    files.insert(
        "https://reg.example.com/themes.json".to_string(),
        index.into_bytes(),
    );
    files.insert("https://themes.example.com/demo.zip".to_string(), asset);
    let fetch: HttpFetch = Arc::new(move |url: &str| -> auris_core::Result<Vec<u8>> {
        files
            .get(url)
            .cloned()
            .ok_or_else(|| auris_core::AurisError::other(format!("404: {url}")))
    });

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
    let mut state = AppState::new(engine, library, sources, updater, root.clone());
    state.theme_fetch = Some(fetch);
    // capture config.toml persistence
    let persisted: Arc<std::sync::RwLock<Option<auris_core::Settings>>> =
        Arc::new(std::sync::RwLock::new(None));
    let p2 = persisted.clone();
    state.settings_sink = Some(Arc::new(move |s: &auris_core::Settings| {
        *p2.write().unwrap() = Some(s.clone());
    }));
    // the registry URL must match the injected fetch map
    state.settings.write().unwrap().themes.registry_url =
        "https://reg.example.com/themes.json".into();

    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    tokio::spawn(async move {
        axum::serve(listener, router(state)).await.unwrap();
    });
    (format!("http://{addr}"), root, persisted)
}

#[tokio::test]
async fn theme_catalog_served_then_cached_then_refresh() {
    let (base, root, _p) = spawn_server().await;
    let http = reqwest::Client::new();

    let v: serde_json::Value = http
        .get(format!("{base}/api/themes/catalog"))
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    assert_eq!(v["version"], 1);
    assert_eq!(v["cached"], false);
    assert_eq!(v["themes"][0]["id"], "demo");
    assert_eq!(
        v["themes"][0]["preview_url"],
        "https://themes.example.com/demo.png"
    );
    assert_eq!(v["registry_url"], "https://reg.example.com/themes.json");

    // second call: served from the disk cache
    let v: serde_json::Value = http
        .get(format!("{base}/api/themes/catalog"))
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    assert_eq!(v["cached"], true);

    // refresh=true: re-downloaded
    let v: serde_json::Value = http
        .get(format!("{base}/api/themes/catalog?refresh=true"))
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    assert_eq!(v["cached"], false);

    assert!(root.join("theme-catalog.json").exists());
    let _ = std::fs::remove_dir_all(&root);
}

#[tokio::test]
async fn install_theme_from_catalog_installs_and_activates() {
    let (base, root, persisted) = spawn_server().await;
    let http = reqwest::Client::new();

    let resp = http
        .post(format!("{base}/api/themes/demo/install-from-catalog"))
        .send()
        .await
        .unwrap();
    assert!(resp.status().is_success(), "status={}", resp.status());
    let v: serde_json::Value = resp.json().await.unwrap();
    assert_eq!(v["pack"]["id"], "demo");
    assert_eq!(v["pack"]["preview"], true);
    assert_eq!(v["pack"]["has_settings"], true);
    assert_eq!(v["activated"], true);

    // pack files extracted into <data-dir>/themes/
    assert!(root.join("themes/demo.css").exists());
    assert!(root.join("themes/demo.json").exists());
    assert!(root.join("themes/demo.png").exists());

    // the theme was activated + persisted to config.toml
    let settings: serde_json::Value = http
        .get(format!("{base}/api/settings"))
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    assert_eq!(settings["appearance"]["theme"], "demo");
    let saved = persisted.read().unwrap().clone().unwrap();
    assert_eq!(saved.appearance.theme, "demo");

    // the theme appears in GET /api/packs with preview + schema flags
    let packs: serde_json::Value = http
        .get(format!("{base}/api/packs"))
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    let demo = packs["themes"]
        .as_array()
        .unwrap()
        .iter()
        .find(|t| t["id"] == "demo")
        .expect("demo listé");
    assert_eq!(demo["preview"], true);
    assert_eq!(demo["has_settings"], true);
    assert_eq!(demo["builtin"], false);

    // theme assets are served
    let resp = http
        .get(format!("{base}/api/packs/theme-asset/demo.png"))
        .send()
        .await
        .unwrap();
    assert!(resp.status().is_success());
    let resp = http
        .get(format!("{base}/api/packs/theme-asset/demo.json"))
        .send()
        .await
        .unwrap();
    assert!(resp.status().is_success());
    let schema: serde_json::Value = resp.json().await.unwrap();
    assert_eq!(schema["id"], "demo");
    assert_eq!(schema["settings"][0]["key"], "accent");
    // unknown asset -> 404/400
    let resp = http
        .get(format!("{base}/api/packs/theme-asset/nope.png"))
        .send()
        .await
        .unwrap();
    assert_eq!(resp.status(), 404);

    // double install -> error
    let resp = http
        .post(format!("{base}/api/themes/demo/install-from-catalog"))
        .send()
        .await
        .unwrap();
    assert!(!resp.status().is_success());

    // unknown id -> error
    let resp = http
        .post(format!("{base}/api/themes/inconnu/install-from-catalog"))
        .send()
        .await
        .unwrap();
    assert!(!resp.status().is_success());

    let _ = std::fs::remove_dir_all(&root);
}

#[tokio::test]
async fn put_settings_modules_persists_and_applies() {
    let (base, root, persisted) = spawn_server().await;
    let http = reqwest::Client::new();

    // all modules on by default
    let settings: serde_json::Value = http
        .get(format!("{base}/api/settings"))
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    assert_eq!(settings["modules"]["flow"], true);
    assert_eq!(settings["modules"]["rich_presence"], true);

    // toggle two modules off via the dedicated endpoint
    let mut mods = settings["modules"].clone();
    mods["flow"] = serde_json::json!(false);
    mods["sing"] = serde_json::json!(false);
    let resp = http
        .put(format!("{base}/api/settings/modules"))
        .json(&mods)
        .send()
        .await
        .unwrap();
    assert!(resp.status().is_success(), "status={}", resp.status());
    let back: serde_json::Value = resp.json().await.unwrap();
    assert_eq!(back["flow"], false);
    assert_eq!(back["sing"], false);
    assert_eq!(back["automix"], true);

    // applied live: GET /api/settings reflects it immediately
    let settings: serde_json::Value = http
        .get(format!("{base}/api/settings"))
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    assert_eq!(settings["modules"]["flow"], false);

    // persisted to config.toml via the settings sink
    let saved = persisted.read().unwrap().clone().unwrap();
    assert!(!saved.modules.flow);
    assert!(!saved.modules.sing);
    assert!(saved.modules.automix);

    let _ = std::fs::remove_dir_all(&root);
}
