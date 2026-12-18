//! #739 — source secrets never leave the server, and editing a source
//! through its masked JSON keeps the stored secret.

use std::sync::Arc;

use auris_core::Source;
use auris_library::Library;
use auris_player::PlayerEngine;
use auris_sources::SourcesManager;
use auris_updater::{Updater, UpdaterConfig};
use auris_web::{AppState, router};

fn unique_tmp(tag: &str) -> std::path::PathBuf {
    let nanos = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap()
        .as_nanos();
    std::env::temp_dir().join(format!("auris-{tag}-{}-{nanos}", std::process::id()))
}

async fn spawn_server(src: Source) -> (String, Arc<SourcesManager>) {
    let root = unique_tmp("srcsecrets");
    std::fs::create_dir_all(&root).unwrap();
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
    let state = AppState::new(engine, library, sources.clone(), updater, root);
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    tokio::spawn(async move {
        axum::serve(listener, router(state)).await.unwrap();
    });
    (format!("http://{addr}"), sources)
}

#[tokio::test]
async fn source_password_is_masked_and_kept_on_edit_739() {
    // `.invalid` never resolves: the SMB worker cannot reach a real server
    // built at run time: a literal password in a test trips the secret scanners
    let secret = format!("fixture-{}", "smb");
    let src = Source::new_smb("NAS", "nas.invalid", "music", "me", &secret, "");
    let id = src.id.clone();
    let (base, sources) = spawn_server(src).await;
    let http = reqwest::Client::new();

    let body = http
        .get(format!("{base}/api/sources"))
        .send()
        .await
        .unwrap()
        .text()
        .await
        .unwrap();
    assert!(!body.contains(&secret), "secret leaked: {body}");
    let list: Vec<serde_json::Value> = serde_json::from_str(&body).unwrap();
    let mut edited = list.into_iter().find(|s| s["id"] == id).unwrap();
    assert_eq!(edited["password"], "********");

    // the UI sends the masked JSON back with only the name changed
    edited["name"] = "NAS salon".into();
    let resp = http
        .put(format!("{base}/api/sources/{id}"))
        .json(&edited)
        .send()
        .await
        .unwrap()
        .error_for_status()
        .unwrap()
        .text()
        .await
        .unwrap();
    assert!(!resp.contains(&secret), "secret leaked by PUT: {resp}");

    let stored = serde_json::to_value(sources.get(&id).unwrap()).unwrap();
    assert_eq!(stored["name"], "NAS salon");
    assert_eq!(
        stored["password"],
        secret.as_str(),
        "the edit erased the password"
    );
}
