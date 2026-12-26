//! The switch of the Subsonic API (#1087): off, every `/rest` call is refused
//! before anything is read or written.

use std::sync::Arc;

use auris_library::Library;
use auris_player::PlayerEngine;
use auris_sources::SourcesManager;
use auris_updater::{Updater, UpdaterConfig};
use auris_web::{AppState, router};
use serde_json::{Value, json};

struct Server {
    http: reqwest::Client,
    base: String,
    state: AppState,
    root: std::path::PathBuf,
}

impl Server {
    async fn start() -> Self {
        let root = std::env::temp_dir().join(format!("auris-subsw-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&root).unwrap();
        let sources = Arc::new(SourcesManager::new(vec![]).unwrap());
        let library = Arc::new(Library::open(&root.join("db"), sources.clone()).unwrap());
        let engine = PlayerEngine::start(sources.clone(), None, 80, false);
        let updater = Arc::new(Updater::new(UpdaterConfig {
            auto_check: false,
            ..Default::default()
        }));
        let state = AppState::new(engine, library, sources, updater, root.clone());
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let base = format!("http://{}", listener.local_addr().unwrap());
        let served = state.clone();
        tokio::spawn(async move {
            axum::serve(listener, router(served)).await.unwrap();
        });
        Self {
            http: reqwest::Client::new(),
            base,
            state,
            root,
        }
    }

    /// Flips the switch as the settings page does.
    async fn switch(&self, on: bool) {
        let mut settings: Value = self.get("/api/settings").await;
        settings["network"]["subsonic_server"] = json!(on);
        self.http
            .put(format!("{}/api/settings", self.base))
            .json(&settings)
            .send()
            .await
            .unwrap()
            .error_for_status()
            .unwrap();
    }

    async fn get(&self, path: &str) -> Value {
        self.http
            .get(format!("{}{path}", self.base))
            .send()
            .await
            .unwrap()
            .json()
            .await
            .unwrap()
    }

    async fn rest(&self, call: &str) -> Value {
        let sep = if call.contains('?') { '&' } else { '?' };
        self.get(&format!("/rest/{call}{sep}f=json")).await["subsonic-response"].clone()
    }
}

impl Drop for Server {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.root);
    }
}

const CALLS: &[&str] = &[
    "ping",
    "ping.view",
    "getOpenSubsonicExtensions",
    "getLicense",
    "search3?query=",
    "getAlbumList2?type=newest",
    "stream?id=x",
    "getCoverArt?id=x",
    "createPlaylist?name=written",
    "startScan",
    "savePlayQueue?id=x",
    "noSuchMethod",
];

#[tokio::test]
async fn off_refuses_every_call_and_writes_nothing_1087() {
    let server = Server::start().await;
    assert_eq!(server.rest("ping").await["status"], "ok");
    server.switch(false).await;

    for token in [None, Some("s3cret-token")] {
        server.state.settings.write().unwrap().system.access_token = token.map(str::to_string);
        for call in CALLS {
            let sep = if call.contains('?') { '&' } else { '?' };
            let auth = token.map_or(String::new(), |t| format!("{sep}p={t}"));
            let answer = server.rest(&format!("{call}{auth}")).await;
            assert_eq!(answer["status"], "failed", "{call}: {answer}");
            assert_eq!(answer["error"]["code"], 0, "{call}: {answer}");
            assert_eq!(
                answer["error"]["message"], "The Subsonic API is switched off on this server",
                "{call}"
            );
        }
    }
    assert!(
        server.state.library.playlists().is_empty(),
        "nothing written"
    );
    assert!(
        server.state.library.app_queue().is_none(),
        "nothing written"
    );
}

#[tokio::test]
async fn off_answers_in_the_format_asked_and_to_a_posted_form_1087() {
    let server = Server::start().await;
    server.switch(false).await;
    let xml = server
        .http
        .get(format!("{}/rest/ping.view", server.base))
        .send()
        .await
        .unwrap();
    assert_eq!(xml.status(), 200);
    let xml = xml.text().await.unwrap();
    assert!(xml.contains(r#"status="failed""#), "{xml}");
    let posted: Value = server
        .http
        .post(format!("{}/rest/createPlaylist", server.base))
        .header("content-type", "application/x-www-form-urlencoded")
        .body("name=written&f=json")
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    assert_eq!(posted["subsonic-response"]["status"], "failed", "{posted}");
    assert!(server.state.library.playlists().is_empty());
}

#[tokio::test]
async fn on_again_answers_without_a_restart_1087() {
    let server = Server::start().await;
    server.switch(false).await;
    assert_eq!(server.rest("ping").await["status"], "failed");
    server.switch(true).await;
    assert_eq!(server.rest("ping").await["status"], "ok");
}
