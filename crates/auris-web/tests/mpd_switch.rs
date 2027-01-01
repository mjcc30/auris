//! The switch of the MPD server (#1087): off closes the port and ends the
//! connections, on opens it again, and a port taken by another program is told.

mod mpd_common;

use std::net::{Ipv4Addr, SocketAddr};
use std::sync::Arc;
use std::time::Duration;

use auris_core::ZipWriter;
use auris_library::Library;
use auris_player::PlayerEngine;
use auris_sources::SourcesManager;
use auris_updater::{Updater, UpdaterConfig};
use auris_web::{AppState, router};
use mpd_common::Port;
use serde_json::{Value, json};
use tokio::io::{AsyncBufReadExt, BufReader, Lines};
use tokio::net::TcpStream;

struct Server {
    http: reqwest::Client,
    base: String,
    state: AppState,
    mpd: SocketAddr,
    root: std::path::PathBuf,
    /// Given back once the server is closed.
    _reserved: Port,
}

impl Server {
    /// Web server with MPD configured on a free port, not opened yet.
    async fn start() -> Self {
        let root = std::env::temp_dir().join(format!("auris-mpdsw-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&root).unwrap();
        let sources = Arc::new(SourcesManager::new(vec![]).unwrap());
        let library = Arc::new(Library::open(&root.join("db"), sources.clone()).unwrap());
        let engine = PlayerEngine::start(sources.clone(), None, 80, false);
        let updater = Arc::new(Updater::new(UpdaterConfig {
            auto_check: false,
            ..Default::default()
        }));
        let state = AppState::new(engine, library, sources, updater, root.clone());
        let port = Port::take();
        let mpd = SocketAddr::from((Ipv4Addr::LOCALHOST, port.number));
        state.mpd.listen_on(mpd);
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
            mpd,
            root,
            _reserved: port,
        }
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

    /// Flips the switch as the settings page does.
    async fn switch(&self, on: bool) {
        let mut settings = self.get("/api/settings").await;
        settings["network"]["mpd_server"] = json!(on);
        self.http
            .put(format!("{}/api/settings", self.base))
            .json(&settings)
            .send()
            .await
            .unwrap()
            .error_for_status()
            .unwrap();
    }

    async fn mpd_status(&self) -> Value {
        self.get("/api/music-apps").await["mpd"].clone()
    }

    async fn post(&self, path: &str, body: Vec<u8>, content_type: &str) {
        self.http
            .post(format!("{}{path}", self.base))
            .header("content-type", content_type)
            .body(body)
            .send()
            .await
            .unwrap()
            .error_for_status()
            .unwrap();
    }
}

impl Drop for Server {
    fn drop(&mut self) {
        self.state.apply_mpd(false);
        let _ = std::fs::remove_dir_all(&self.root);
    }
}

type Client = Lines<BufReader<TcpStream>>;

/// A connected client that read the greeting.
async fn connect(addr: SocketAddr) -> Client {
    let sock = TcpStream::connect(addr).await.unwrap();
    let mut lines = BufReader::new(sock).lines();
    let greeting = lines.next_line().await.unwrap().unwrap();
    assert_eq!(greeting, "OK MPD 0.24.0");
    lines
}

async fn assert_ended(mut client: Client) {
    let end = tokio::time::timeout(Duration::from_secs(5), client.next_line())
        .await
        .expect("the connection stayed open");
    assert!(matches!(end, Ok(None) | Err(_)), "{end:?}");
}

/// Nothing listens: another program can take the port.
fn assert_closed(addr: SocketAddr) {
    std::net::TcpListener::bind(addr).expect("the port is still open");
}

#[tokio::test]
async fn off_closes_the_port_and_ends_the_connections_1087() {
    let server = Server::start().await;
    server.state.apply_mpd(true);
    let (first, second) = (connect(server.mpd).await, connect(server.mpd).await);
    assert_eq!(
        server.mpd_status().await,
        json!({ "port": server.mpd.port(), "listening": true, "error": null })
    );

    server.switch(false).await;
    assert_closed(server.mpd);
    assert_ended(first).await;
    assert_ended(second).await;
    assert_eq!(
        server.mpd_status().await,
        json!({ "port": server.mpd.port(), "listening": false, "error": null })
    );

    server.switch(true).await;
    drop(connect(server.mpd).await);
    assert_eq!(server.mpd_status().await["listening"], true);
}

#[tokio::test]
async fn saving_another_setting_keeps_the_connections_1087() {
    let server = Server::start().await;
    server.state.apply_mpd(true);
    let mut client = connect(server.mpd).await;
    server.switch(true).await;
    use tokio::io::AsyncWriteExt;
    client.get_mut().write_all(b"ping\n").await.unwrap();
    assert_eq!(client.next_line().await.unwrap().unwrap(), "OK");
}

#[tokio::test]
async fn a_taken_port_is_told_and_opens_once_free_1087() {
    let server = Server::start().await;
    let other = std::net::TcpListener::bind(server.mpd).unwrap();
    server.state.apply_mpd(true);
    assert_eq!(
        server.mpd_status().await,
        json!({ "port": server.mpd.port(), "listening": false, "error": "port_in_use" })
    );
    // switched off, the port of the other program is nobody's problem
    server.switch(false).await;
    assert_eq!(server.mpd_status().await["error"], Value::Null);
    drop(other);
    server.switch(true).await;
    assert_eq!(server.mpd_status().await["error"], Value::Null);
    drop(connect(server.mpd).await);
}

#[tokio::test]
async fn a_reset_opens_it_and_a_restore_follows_the_backup_1087() {
    let server = Server::start().await;
    server.state.apply_mpd(true);
    server.switch(false).await;
    server
        .post(
            "/api/system/reset",
            br#"{"confirm":"RESET"}"#.to_vec(),
            "application/json",
        )
        .await;
    drop(connect(server.mpd).await);
    let settings = server.get("/api/settings").await;
    assert_eq!(settings["network"]["subsonic_server"], true);
    assert_eq!(settings["network"]["mpd_server"], true);

    // Auris is started again after a reset: sled refuses every change until then
    let server = Server::start().await;
    server.state.apply_mpd(true);
    let mut saved = settings.clone();
    saved["network"]["mpd_server"] = json!(false);
    let mut zip = ZipWriter::new();
    zip.add_file("data/settings.json", saved.to_string().as_bytes());
    let client = connect(server.mpd).await;
    server
        .post("/api/settings/restore", zip.finish(), "application/zip")
        .await;
    assert_ended(client).await;
    assert_closed(server.mpd);
}

#[tokio::test]
async fn a_restored_port_zero_keeps_mpd_off_1087() {
    let mut server = Server::start().await;
    // a second server whose restore sink reads `mpd_port = 0`, as the binary does
    server.state.config_restore_sink = Some(Arc::new(|_: &[u8]| Ok(true)));
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    server.base = format!("http://{}", listener.local_addr().unwrap());
    let served = server.state.clone();
    tokio::spawn(async move {
        axum::serve(listener, router(served)).await.unwrap();
    });
    server.state.apply_mpd(true);

    // made before the switch existed: its settings do not name it
    let mut old = server.get("/api/settings").await;
    old["network"] = json!({ "hostname": null, "dlna_renderer": true });
    let mut zip = ZipWriter::new();
    zip.add_file("config.toml", b"mpd_port = 0\n");
    zip.add_file("data/settings.json", old.to_string().as_bytes());
    server
        .post("/api/settings/restore", zip.finish(), "application/zip")
        .await;
    assert_closed(server.mpd);
    assert_eq!(
        server.get("/api/settings").await["network"]["mpd_server"],
        false
    );
}
