//! Nothing is written when the folder of the music source is missing (NAS not
//! mounted, USB disk unplugged): creating it again would send the files to the
//! system disk — #1010.

use std::io::{BufRead, BufReader, Write};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{Duration, Instant};

use auris_core::{Source, SourceKind};
use auris_library::Library;
use auris_player::PlayerEngine;
use auris_sources::SourcesManager;
use auris_updater::{Updater, UpdaterConfig};
use auris_web::{AppState, router};
use serde_json::{Value, json};

const TRACK: &[u8] = b"a track held by the second source";

/// Endless-enough HTTP stream on 127.0.0.1; `/late` answers after 2 s.
fn spawn_stream() -> String {
    let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let base = format!("http://{}", listener.local_addr().unwrap());
    std::thread::spawn(move || {
        for stream in listener.incoming() {
            let mut stream = stream.unwrap();
            std::thread::spawn(move || {
                let mut request = BufReader::new(stream.try_clone().unwrap());
                let mut first = String::new();
                request.read_line(&mut first).ok()?;
                let mut line = String::new();
                while request.read_line(&mut line).ok()? > 2 {
                    line.clear();
                }
                if first.contains("/late") {
                    std::thread::sleep(Duration::from_secs(2));
                }
                let head = "HTTP/1.1 200 OK\r\nContent-Type: audio/mpeg\r\n\
                            icy-name: TestRadio\r\nConnection: close\r\n\r\n";
                stream.write_all(head.as_bytes()).ok()?;
                for _ in 0..40 {
                    stream.write_all(&[7u8; 16 * 1024]).ok()?;
                    std::thread::sleep(Duration::from_millis(100));
                }
                Some(())
            });
        }
    });
    base
}

struct Server {
    base: String,
    /// Folder of the first local source: where Auris writes.
    music: PathBuf,
    /// Folder of the second local source: never a silent fallback.
    other: PathBuf,
    stream: String,
    http: reqwest::Client,
}

async fn spawn_server() -> Server {
    let root = std::env::temp_dir().join(format!("auris-1010-{}", uuid::Uuid::new_v4()));
    let music = root.join("music");
    let other = root.join("other");
    std::fs::create_dir_all(&music).unwrap();
    std::fs::create_dir_all(&other).unwrap();
    std::fs::write(other.join("track.mp3"), TRACK).unwrap();
    let stream = spawn_stream();

    let local = |id: &str, path: &Path| {
        let mut s = Source::new_local(id, path.to_str().unwrap());
        s.id = id.into();
        s
    };
    let mut slow = local("slow", &other);
    slow.kind = SourceKind::Radio {
        url: format!("{stream}/slow"),
    };
    let sources = Arc::new(
        SourcesManager::new(vec![local("music", &music), local("other", &other), slow]).unwrap(),
    );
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
    auris_web::downloads::spawn_worker(state.clone(), state.downloads.clone());

    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let base = format!("http://{}", listener.local_addr().unwrap());
    tokio::spawn(async move {
        axum::serve(listener, router(state)).await.unwrap();
    });
    Server {
        base,
        music,
        other,
        stream,
        http: reqwest::Client::new(),
    }
}

impl Server {
    async fn post(&self, path: &str, body: Value) -> (u16, Value) {
        let url = format!("{}{path}", self.base);
        let r = self.http.post(url).json(&body).send().await.unwrap();
        (r.status().as_u16(), r.json().await.unwrap_or_default())
    }

    async fn get(&self, path: &str) -> Value {
        let url = format!("{}{path}", self.base);
        self.http
            .get(url)
            .send()
            .await
            .unwrap()
            .json()
            .await
            .unwrap()
    }

    /// Polls the only download job until `done` accepts it.
    async fn job(&self, done: impl Fn(&Value) -> bool) -> Value {
        let deadline = Instant::now() + Duration::from_secs(20);
        loop {
            let job = self.get("/api/downloads").await["jobs"][0].clone();
            if done(&job) {
                return job;
            }
            assert!(Instant::now() < deadline, "job stuck: {job}");
            tokio::time::sleep(Duration::from_millis(50)).await;
        }
    }

    async fn finished_job(&self) -> Value {
        self.job(|j| j["status"] == "done" || j["status"] == "error")
            .await
    }

    /// The error names the missing folder, and the folder is still missing.
    fn assert_refused(&self, error: &Value) {
        let error = error.as_str().unwrap_or_default();
        assert!(
            error.contains(self.music.to_str().unwrap()),
            "the folder is not named: {error}"
        );
        assert!(!self.music.exists(), "the folder was created again");
        assert_eq!(
            std::fs::read_dir(&self.other).unwrap().count(),
            1,
            "written into the second source"
        );
    }
}

#[tokio::test]
async fn download_is_refused_without_the_folder_and_retried_once_it_is_back() {
    let s = spawn_server().await;
    std::fs::remove_dir_all(&s.music).unwrap();

    let (status, job) = s
        .post("/api/downloads", json!({"uri": "src://other/track.mp3"}))
        .await;
    assert_eq!(status, 200, "{job}");
    let failed = s.finished_job().await;
    assert_eq!(failed["status"], "error");
    s.assert_refused(&failed["error"]);

    std::fs::create_dir(&s.music).unwrap();
    let id = failed["id"].as_str().unwrap();
    s.post(
        &format!("/api/downloads/{id}/action"),
        json!({"action": "retry"}),
    )
    .await;
    let done = s.finished_job().await;
    assert_eq!(done["status"], "done", "{done}");
    let file = s
        .music
        .join("Téléchargements")
        .join(done["file_name"].as_str().unwrap());
    assert_eq!(std::fs::read(file).unwrap(), TRACK);
}

#[tokio::test]
async fn folder_lost_during_a_download_is_named_and_not_created_again() {
    let s = spawn_server().await;
    s.post("/api/downloads", json!({"uri": "src://slow/slow"}))
        .await;
    s.job(|j| j["done_bytes"].as_u64() > Some(0)).await;
    std::fs::remove_dir_all(&s.music).unwrap();

    let failed = s.finished_job().await;
    assert_eq!(failed["status"], "error", "{failed}");
    s.assert_refused(&failed["error"]);
}

#[tokio::test]
async fn recording_is_refused_without_the_folder_and_works_once_it_is_back() {
    let s = spawn_server().await;
    std::fs::remove_dir_all(&s.music).unwrap();
    let body = json!({"url": format!("{}/radio", s.stream)});

    let (status, refused) = s.post("/api/radio/record/start", body.clone()).await;
    assert_eq!(status, 400, "{refused}");
    s.assert_refused(&refused["error"]);

    std::fs::create_dir(&s.music).unwrap();
    let (status, started) = s.post("/api/radio/record/start", body).await;
    assert_eq!(status, 200, "{started}");
    tokio::time::sleep(Duration::from_millis(500)).await;
    let (_, stopped) = s.post("/api/radio/record/stop", json!({})).await;
    assert_eq!(stopped["error"], Value::Null);
    let dir = s.music.join("Enregistrements radio").join("TestRadio");
    assert!(dir.is_dir(), "{stopped}");
}

#[tokio::test]
async fn folder_lost_before_the_radio_answers_is_not_created_again() {
    let s = spawn_server().await;
    let body = json!({"url": format!("{}/late", s.stream)});
    let (status, started) = s.post("/api/radio/record/start", body).await;
    assert_eq!(status, 200, "{started}");
    std::fs::remove_dir_all(&s.music).unwrap();

    let deadline = Instant::now() + Duration::from_secs(10);
    let failed = loop {
        let st = s.get("/api/radio/record/status").await;
        if !st["error"].is_null() || st["bytes_written"].as_u64() > Some(0) {
            break st;
        }
        assert!(Instant::now() < deadline, "no answer: {st}");
        tokio::time::sleep(Duration::from_millis(50)).await;
    };
    assert!(!s.music.exists(), "the folder was created again: {failed}");
    assert!(!failed["error"].is_null(), "{failed}");
    s.post("/api/radio/record/stop", json!({})).await;
}

#[tokio::test]
async fn rip_is_refused_without_the_folder() {
    let s = spawn_server().await;
    std::fs::remove_dir_all(&s.music).unwrap();

    let (status, refused) = s.post("/api/ripcd/rip", json!({})).await;
    assert_eq!(status, 400, "{refused}");
    s.assert_refused(&refused["error"]);

    // folder back: the rip goes on to whipper, which a test machine may not have
    std::fs::create_dir(&s.music).unwrap();
    let (_, next) = s.post("/api/ripcd/rip", json!({})).await;
    let error = next["error"].as_str().unwrap_or_default();
    assert!(!error.contains(s.music.to_str().unwrap()), "{error}");
}
