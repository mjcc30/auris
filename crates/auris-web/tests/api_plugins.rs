//! Integration tests: community plugin catalog (#154) — `GET /api/plugins/catalog`
//! (injected fetch, cache) and `POST /api/plugins/{id}/install-from-catalog`
//! (zip asset, sha256, install + enable) against a spawned router.

use std::collections::HashMap;
use std::io::Write;
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};

use auris_core::Source;
use auris_library::Library;
use auris_player::PlayerEngine;
use auris_plugins::catalog::HttpFetch;
use auris_sources::SourcesManager;
use auris_updater::{Updater, UpdaterConfig};
use auris_web::{AppState, router};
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

/// Spawns the router with an in-memory HTTP fetch serving `index.json` + one
/// zip plugin asset. Returns (base_url, data_dir).
async fn spawn_server() -> (String, std::path::PathBuf) {
    let root = unique_tmp("plugins");
    std::fs::create_dir_all(&root).unwrap();

    let bin_rel = "bin/demo-plugin";
    let manifest = format!(
        "[plugin]\nid = \"demo\"\nname = \"Démo\"\nversion = \"1.0.0\"\ncategory = \"ui\"\nlicense = \"AGPL-3.0-only\"\ndescription = \"Plugin de démo\"\n\n[install]\nbin = \"{bin_rel}\"\n"
    );
    let asset = make_zip(&[
        ("auris-plugin.toml", manifest.as_bytes()),
        (bin_rel, b"#!/bin/sh\necho demo\n"),
    ]);
    let sha = hex(&asset);
    let index = format!(
        r#"{{"version": 1, "updated_at": "2026-12-08T00:00:00Z", "plugins": [{{"id": "demo", "name": "Démo", "version": "1.0.0", "category": "ui", "authors": ["Alice"], "license": "AGPL-3.0-only", "description": "Plugin de démo", "asset_url": "https://plugins.example.com/demo.zip", "sha256": "{sha}", "bin": "{bin_rel}"}}]}}"#
    );

    let mut files: HashMap<String, Vec<u8>> = HashMap::new();
    files.insert(
        "https://reg.example.com/index.json".to_string(),
        index.into_bytes(),
    );
    files.insert("https://plugins.example.com/demo.zip".to_string(), asset);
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
    state.plugin_fetch = Some(fetch);
    // the registry URL must match the injected fetch map
    state.settings.write().unwrap().plugins.registry_url =
        "https://reg.example.com/index.json".into();

    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    tokio::spawn(async move {
        axum::serve(listener, router(state)).await.unwrap();
    });
    (format!("http://{addr}"), root)
}

#[tokio::test]
async fn catalog_est_servi_puis_cache() {
    let (base, root) = spawn_server().await;
    let http = reqwest::Client::new();

    let v: serde_json::Value = http
        .get(format!("{base}/api/plugins/catalog"))
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    assert_eq!(v["version"], 1);
    assert_eq!(v["cached"], false);
    assert!(v["fetched_at"].is_number());
    assert_eq!(v["plugins"][0]["id"], "demo");
    assert_eq!(v["registry_url"], "https://reg.example.com/index.json");

    // second appel : servi par le cache disque
    let v: serde_json::Value = http
        .get(format!("{base}/api/plugins/catalog"))
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    assert_eq!(v["cached"], true);

    // refresh=1: re-downloaded
    let v: serde_json::Value = http
        .get(format!("{base}/api/plugins/catalog?refresh=true"))
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    assert_eq!(v["cached"], false);

    assert!(root.join("plugin-catalog.json").exists());
    let _ = std::fs::remove_dir_all(&root);
}

#[tokio::test]
async fn install_from_catalog_installe_et_active() {
    let (base, root) = spawn_server().await;
    let http = reqwest::Client::new();

    let resp = http
        .post(format!("{base}/api/plugins/demo/install-from-catalog"))
        .send()
        .await
        .unwrap();
    assert!(resp.status().is_success(), "status={}", resp.status());
    let info: serde_json::Value = resp.json().await.unwrap();
    assert_eq!(info["id"], "demo");
    assert_eq!(info["enabled"], true);

    // the plugin shows up in the list, enabled, with its binary extracted
    let v: serde_json::Value = http
        .get(format!("{base}/api/plugins"))
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    let demo = v
        .as_array()
        .unwrap()
        .iter()
        .find(|p| p["id"] == "demo")
        .expect("demo installé");
    assert_eq!(demo["enabled"], true);
    assert_eq!(demo["bin"], "bin/demo-plugin");
    assert!(root.join("plugins/demo/auris-plugin.toml").exists());
    assert!(root.join("plugins/demo/bin/demo-plugin").exists());

    // double install -> erreur
    let resp = http
        .post(format!("{base}/api/plugins/demo/install-from-catalog"))
        .send()
        .await
        .unwrap();
    assert!(!resp.status().is_success());

    // id inconnu du catalogue -> erreur
    let resp = http
        .post(format!("{base}/api/plugins/inconnu/install-from-catalog"))
        .send()
        .await
        .unwrap();
    assert!(!resp.status().is_success());

    let _ = std::fs::remove_dir_all(&root);
}
