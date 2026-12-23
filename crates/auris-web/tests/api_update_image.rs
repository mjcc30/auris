//! The update routes of an instance run from the container image (#952). A test
//! binary of its own: the image marker is a process-wide environment variable.

use std::sync::{Arc, Mutex};

use auris_library::Library;
use auris_player::PlayerEngine;
use auris_sources::SourcesManager;
use auris_updater::{Updater, UpdaterConfig};
use auris_web::{AppState, router};

#[tokio::test]
async fn an_image_refuses_the_install_and_stays_on_stable() {
    // Safety: the only test of this binary, set before any other thread reads it.
    unsafe { std::env::set_var("AURIS_CONTAINER_IMAGE", "1") };
    let root = std::env::temp_dir().join(format!("auris-web-image-{}", std::process::id()));
    std::fs::create_dir_all(&root).unwrap();
    let sources = Arc::new(SourcesManager::new(Vec::new()).unwrap());
    let library = Arc::new(Library::open(&root, sources.clone()).unwrap());
    let engine = PlayerEngine::start(sources.clone(), None, 80, false);
    let updater = Arc::new(Updater::new(UpdaterConfig {
        auto_check: false,
        ..Default::default()
    }));
    let saved: Arc<Mutex<Vec<String>>> = Arc::default();
    let sink = saved.clone();
    let mut state = AppState::new(engine, library, sources, updater, root.clone());
    state.channel_sink = Some(Arc::new(move |ch: String| sink.lock().unwrap().push(ch)));
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let base = format!("http://{}", listener.local_addr().unwrap());
    tokio::spawn(async move { axum::serve(listener, router(state)).await.unwrap() });

    let http = reqwest::Client::new();
    let post = |path: &str, body: serde_json::Value| {
        let request = http.post(format!("{base}{path}")).json(&body);
        async move {
            let answer = request.send().await.unwrap();
            answer.json::<serde_json::Value>().await.unwrap()
        }
    };

    let v = post("/api/system/update", serde_json::json!({})).await;
    assert_eq!(v["updated"], false, "{v}");
    let error = v["error"].as_str().unwrap();
    assert!(error.contains("pull the new image"), "{error}");

    // The answer names the channel in use; the choice is still persisted.
    let v = post(
        "/api/system/update/channel",
        serde_json::json!({ "channel": "nightly" }),
    )
    .await;
    assert_eq!(v["channel"], "stable", "{v}");
    assert_eq!(saved.lock().unwrap().as_slice(), ["nightly"]);
}
