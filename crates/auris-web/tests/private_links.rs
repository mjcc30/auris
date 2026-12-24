//! #1039: a link can be private (address of the listener, signature,
//! password). The radio recorder, the podcasts, the downloads and the WebDAV
//! backup keep it out of the log and of their error messages.

use std::io::{Read, Write};
use std::net::TcpListener;
use std::path::PathBuf;
use std::sync::{Arc, LazyLock, Mutex};
use std::time::{Duration, Instant};

use auris_core::{Source, Track};
use auris_library::Library;
use auris_player::PlayerEngine;
use auris_sources::SourcesManager;
use auris_updater::{Updater, UpdaterConfig};
use auris_web::recorder::RecorderHub;
use auris_web::{AppState, router};
use serde_json::{Value, json};

const QUERY: &str = "?ip=198.51.100.7&sig=SECRETMARK";
const PRIVATE: [&str; 3] = ["SECRETMARK", "198.51.100.7", "PASSMARK"];
/// Fail-safe only: the tests never wait this long when they pass.
const GIVE_UP: Duration = Duration::from_secs(20);

/// Everything logged by this process: the recorder has its own thread.
static LOG: LazyLock<Arc<Mutex<Vec<u8>>>> = LazyLock::new(|| {
    let log = Arc::new(Mutex::new(Vec::new()));
    let writer = log.clone();
    tracing_subscriber::fmt()
        .with_env_filter("info")
        .with_writer(move || Writer(writer.clone()))
        .init();
    log
});

struct Writer(Arc<Mutex<Vec<u8>>>);

impl Write for Writer {
    fn write(&mut self, buf: &[u8]) -> std::io::Result<usize> {
        self.0.lock().unwrap().extend_from_slice(buf);
        Ok(buf.len())
    }
    fn flush(&mut self) -> std::io::Result<()> {
        Ok(())
    }
}

/// A server that answers `/feed` with a text and refuses the rest.
fn server() -> String {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let addr = listener.local_addr().unwrap();
    std::thread::spawn(move || {
        for mut sock in listener.incoming().flatten() {
            let mut buf = [0u8; 8192];
            let n = sock.read(&mut buf).unwrap_or(0);
            let feed = String::from_utf8_lossy(&buf[..n]).contains(" /feed");
            let answer = if feed {
                "200 OK\r\nContent-Length: 4\r\nConnection: close\r\n\r\ntext"
            } else {
                "500 Oops\r\nContent-Length: 0\r\nConnection: close\r\n\r\n"
            };
            let _ = sock.write_all(format!("HTTP/1.1 {answer}").as_bytes());
        }
    });
    addr.to_string()
}

/// Address where nobody listens.
fn closed_port() -> String {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    listener.local_addr().unwrap().to_string()
}

fn tmp(tag: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("auris-{tag}-{}", uuid::Uuid::new_v4()));
    std::fs::create_dir_all(dir.join("music")).unwrap();
    dir
}

/// `text` says where it failed (`link`), without the private parts.
fn assert_public(text: &str, link: &str) {
    for mark in PRIVATE {
        assert!(!text.contains(mark), "{mark} in: {text}");
    }
    assert!(text.contains(link), "no {link} in: {text}");
}

#[test]
fn a_failed_recording_keeps_the_link_private() {
    LazyLock::force(&LOG);
    let dir = tmp("rec-private");
    for host in [server(), closed_port()] {
        let link = format!("http://{host}/radio");
        let hub = RecorderHub::new();
        hub.start(&format!("http://bob:PASSMARK@{host}/radio{QUERY}"), &dir)
            .unwrap();
        let since = Instant::now();
        let error = loop {
            if let Some(e) = hub.status().error {
                break e;
            }
            assert!(since.elapsed() < GIVE_UP, "the recording did not fail");
            std::thread::sleep(Duration::from_millis(20));
        };
        assert_public(&error, &link);
        // waits for the end of the thread, which logs after it set the error
        hub.stop().unwrap();
        let log = String::from_utf8(LOG.lock().unwrap().clone()).unwrap();
        let lines: Vec<&str> = log.lines().filter(|l| l.contains(&host)).collect();
        assert_public(&lines.join("\n"), &link);
    }
    let _ = std::fs::remove_dir_all(&dir);
}

/// A server whose library knows `track`, a plain web link already played.
async fn app(track: &str) -> (String, PathBuf) {
    let root = tmp("private");
    let music = Source::new_local("loc", root.join("music").to_str().unwrap());
    let sources = Arc::new(SourcesManager::new(vec![music]).unwrap());
    let library = Arc::new(Library::open(&root.join("db"), sources.clone()).unwrap());
    library
        .upsert_track(&Track::new(track.into(), "http".into()))
        .unwrap();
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
    auris_web::downloads::spawn_worker(state.clone(), state.downloads.clone());
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    tokio::spawn(async move {
        axum::serve(listener, router(state)).await.unwrap();
    });
    (format!("http://{addr}"), root)
}

async fn error_of(req: reqwest::RequestBuilder) -> String {
    let answer: Value = req.send().await.unwrap().json().await.unwrap();
    answer["error"].as_str().unwrap().to_string()
}

#[tokio::test(flavor = "multi_thread")]
async fn a_failed_podcast_backup_or_download_keeps_the_link_private() {
    let (server, closed) = (server(), closed_port());
    let track = format!("http://bob:PASSMARK@{closed}/played.mp3{QUERY}");
    let (base, root) = app(&track).await;
    let http = reqwest::Client::new();

    for (host, path) in [(&closed, "/pod"), (&server, "/pod"), (&server, "/feed")] {
        let url = format!("http://bob:PASSMARK@{host}{path}{QUERY}");
        let link = format!("http://{host}{path}");
        let feed = http
            .get(format!("{base}/api/podcasts/feed"))
            .query(&[("url", &url)]);
        assert_public(&error_of(feed).await, &link);
        if path != "/feed" {
            let restore = http
                .post(format!("{base}/api/settings/restore/webdav"))
                .json(&json!({ "url": url }));
            assert_public(&error_of(restore).await, &link);
            // `<url>/<name>`: the private part is in the middle
            let backup = http
                .post(format!("{base}/api/settings/backup/webdav"))
                .json(&json!({ "url": url, "name": "a.zip" }));
            assert_public(&error_of(backup).await, &link);
        }
        // never played, so it is looked for in the sources
        let unknown = http
            .post(format!("{base}/api/downloads"))
            .json(&json!({ "uri": url }));
        assert_public(&error_of(unknown).await, &link);
    }

    let job = http
        .post(format!("{base}/api/downloads"))
        .json(&json!({ "uri": track }));
    assert!(job.send().await.unwrap().status().is_success());
    let since = Instant::now();
    let error = loop {
        let jobs = http.get(format!("{base}/api/downloads")).send().await;
        let jobs: Value = jobs.unwrap().json().await.unwrap();
        if let Some(e) = jobs["jobs"][0]["error"].as_str() {
            break e.to_string();
        }
        assert!(since.elapsed() < GIVE_UP, "the download did not fail");
        tokio::time::sleep(Duration::from_millis(50)).await;
    };
    assert_public(&error, &format!("http://{closed}/played.mp3"));
    let _ = std::fs::remove_dir_all(&root);
}
