//! Integration tests: host folder browsing (`GET /api/fs/browse`) — #151.
//!
//! The endpoint is read-only: it lists sub-directories of the requested
//! path (roots when no path is given) and rejects anything that is not a
//! readable directory with a 400 JSON error.

use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::Arc;

use auris_core::Source;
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

async fn spawn_server() -> (String, std::path::PathBuf) {
    let root = unique_tmp("fs");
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
    let state = AppState::new(engine, library, sources, updater, root.clone());

    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    tokio::spawn(async move {
        axum::serve(listener, router(state)).await.unwrap();
    });
    (format!("http://{addr}"), root)
}

#[tokio::test]
async fn fs_browse_roots_sans_path() {
    let (base, _root) = spawn_server().await;
    let http = reqwest::Client::new();
    let v: serde_json::Value = http
        .get(format!("{base}/api/fs/browse"))
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    assert_eq!(v["path"], "");
    assert!(!v["dirs"].as_array().unwrap().is_empty()); // at least "/" on Unix
    assert_eq!(v["truncated"], false);
}

#[tokio::test]
async fn fs_browse_liste_les_sous_dossiers() {
    let (base, root) = spawn_server().await;
    std::fs::create_dir_all(root.join("music/rock")).unwrap();
    std::fs::create_dir_all(root.join("music/jazz")).unwrap();
    std::fs::write(root.join("music/note.txt"), "x").unwrap();
    let http = reqwest::Client::new();
    let v: serde_json::Value = http
        .get(format!(
            "{base}/api/fs/browse?path={}",
            urlencoding(root.join("music").to_str().unwrap())
        ))
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    let names: Vec<&str> = v["dirs"]
        .as_array()
        .unwrap()
        .iter()
        .map(|d| d["name"].as_str().unwrap())
        .collect();
    assert_eq!(names, ["jazz", "rock"]); // files excluded, sorted
    assert_eq!(
        v["parent"].as_str().unwrap(),
        root.canonicalize().unwrap().to_string_lossy().as_ref()
    );
}

#[tokio::test]
async fn fs_browse_refuse_fichier_et_chemin_invalide() {
    let (base, root) = spawn_server().await;
    let http = reqwest::Client::new();
    // a regular file is not a directory -> 400 {"error": ...}
    let f = root.join("music/note.txt");
    std::fs::write(&f, "x").unwrap();
    let resp = http
        .get(format!(
            "{base}/api/fs/browse?path={}",
            urlencoding(f.to_str().unwrap())
        ))
        .send()
        .await
        .unwrap();
    assert_eq!(resp.status(), 400);
    let v: serde_json::Value = resp.json().await.unwrap();
    assert!(v["error"].as_str().unwrap().contains("not a directory"));
    // missing path -> 400 too
    let resp = http
        .get(format!(
            "{base}/api/fs/browse?path={}",
            urlencoding(root.join("nope").to_str().unwrap())
        ))
        .send()
        .await
        .unwrap();
    assert_eq!(resp.status(), 400);
}

/// Minimal percent-encoding for the `path` query parameter.
fn urlencoding(s: &str) -> String {
    let mut out = String::new();
    for b in s.bytes() {
        if b.is_ascii_alphanumeric() || matches!(b, b'-' | b'.' | b'_' | b'~' | b'/') {
            out.push(b as char);
        } else {
            out.push_str(&format!("%{b:02X}"));
        }
    }
    out
}
