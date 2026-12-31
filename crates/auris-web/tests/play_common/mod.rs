//! A server with one source, and fake services, for the play tests of #1134.

use std::collections::HashMap;
use std::io::{Read, Write};
use std::path::PathBuf;
use std::sync::{Arc, Mutex};

use async_trait::async_trait;
use auris_core::{AurisError, BrowseEntry, EntryMeta, Result, Source, SourceKind};
use auris_library::Library;
use auris_player::PlayerEngine;
use auris_sources::{SeekRead, SourceBackend, SourcesManager};
use auris_updater::{Updater, UpdaterConfig};
use auris_web::{AppState, router};
use serde_json::{Value, json};

pub const NO_TRACK: &str = "Aucun titre à lire dans ce dossier.";
pub const NOT_OPENED: &str =
    "Impossible d'ouvrir ce dossier : vérifiez la source ou réessayez plus tard.";

fn temp_dir(tag: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("auris-{tag}-{}", uuid::Uuid::new_v4()));
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

/// An HTTP server answering JSON by a part of the request line, else 404.
pub struct Fake {
    pub base: String,
    asked: Arc<Mutex<Vec<String>>>,
}

impl Fake {
    pub fn start(routes: &[(&'static str, &'static str)]) -> Fake {
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let base = format!("http://127.0.0.1:{}", listener.local_addr().unwrap().port());
        let asked = Arc::new(Mutex::new(Vec::new()));
        let (seen, routes) = (asked.clone(), routes.to_vec());
        std::thread::spawn(move || {
            for sock in listener.incoming() {
                let Ok(mut sock) = sock else { continue };
                let mut buf = [0u8; 16384];
                let n = sock.read(&mut buf).unwrap_or(0);
                let req = String::from_utf8_lossy(&buf[..n]);
                let line = req.lines().next().unwrap_or("").to_string();
                let found = routes.iter().find(|(part, _)| line.contains(part));
                let (status, body) = match found {
                    Some((_, body)) => ("200 OK", *body),
                    None => ("404 Not Found", "{}"),
                };
                seen.lock().unwrap().push(line);
                let _ = sock.write_all(
                    format!(
                        "HTTP/1.1 {status}\r\ncontent-type: application/json\r\ncontent-length: {}\r\nconnection: close\r\n\r\n{body}",
                        body.len()
                    )
                    .as_bytes(),
                );
            }
        });
        Fake { base, asked }
    }

    pub fn asked(&self) -> Vec<String> {
        self.asked.lock().unwrap().clone()
    }
}

/// A yt-dlp that lists three videos whatever the address, and logs each call.
pub struct FakeYtdlp(PathBuf);

impl FakeYtdlp {
    pub fn install() -> FakeYtdlp {
        let dir = temp_dir("fake-ytdlp");
        let (name, body) = if cfg!(windows) {
            (
                "yt-dlp.bat",
                "@echo off\r\necho %~4>>\"%~dp0calls.log\"\r\nif not \"%~4\"==\"--flat-playlist\" exit /b 1\r\necho ccc^|Third^|Chan^|100^|NA\r\necho aaa^|First^|Chan^|100^|NA\r\necho bbb^|Second^|Chan^|100^|NA\r\n",
            )
        } else {
            (
                "yt-dlp.sh",
                "#!/bin/sh\necho \"$4\" >> \"$(dirname \"$0\")/calls.log\"\n[ \"$4\" = --flat-playlist ] || exit 1\nprintf '%s\\n' 'ccc|Third|Chan|100|NA' 'aaa|First|Chan|100|NA' 'bbb|Second|Chan|100|NA'\n",
            )
        };
        let path = dir.join(name);
        std::fs::write(&path, body).unwrap();
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o755)).unwrap();
        }
        // SAFETY: the only test of this binary that reads or sets this variable
        unsafe { std::env::set_var("AURIS_YTDLP", &path) };
        FakeYtdlp(dir)
    }

    pub fn listings(&self) -> usize {
        let log = std::fs::read_to_string(self.0.join("calls.log")).unwrap_or_default();
        log.lines()
            .filter(|l| l.trim() == "--flat-playlist")
            .count()
    }
}

/// Three tracks whose ids are not in the order of the list.
pub fn tracks() -> Vec<BrowseEntry> {
    [(30, "Third"), (10, "First"), (20, "Second")]
        .into_iter()
        .map(|(id, title)| BrowseEntry {
            name: format!("A — {title}"),
            uri: format!("src://s/track/{id}"),
            is_dir: false,
            size: None,
            format: None,
            is_audio: true,
            meta: Some(EntryMeta {
                title: title.into(),
                artist: "A".into(),
                album: "Album".into(),
                ..EntryMeta::default()
            }),
        })
        .collect()
}

/// A service with no `stat`: it lists the folders it knows, and refuses every
/// other path, as the real ones do.
struct FakeService {
    source: Source,
    folders: HashMap<String, Vec<BrowseEntry>>,
    cover: Option<String>,
}

#[async_trait]
impl SourceBackend for FakeService {
    fn source(&self) -> &Source {
        &self.source
    }

    fn cover_url(&self, _rel_path: &str) -> Option<String> {
        self.cover.clone()
    }

    async fn list(&self, rel_path: &str) -> Result<Vec<BrowseEntry>> {
        // a folder that takes its time, as a real service does
        if rel_path.ends_with("slow") {
            tokio::time::sleep(std::time::Duration::from_millis(500)).await;
        }
        self.folders
            .get(rel_path)
            .cloned()
            .ok_or_else(|| AurisError::other(format!("unknown path: {rel_path}")))
    }

    async fn open(&self, rel_path: &str) -> Result<Box<dyn SeekRead>> {
        Err(AurisError::other(format!("no audio here: {rel_path}")))
    }
}

/// An Auris server whose only source has the id `s`.
pub struct Server {
    base: String,
    root: PathBuf,
    sources: Arc<SourcesManager>,
    source: Source,
    http: reqwest::Client,
}

impl Server {
    pub async fn start(kind: SourceKind) -> Server {
        Server::with(temp_dir("play-1134"), kind).await
    }

    /// A local source on the `music` folder of the server's own directory.
    pub async fn local() -> Server {
        let root = temp_dir("play-1134");
        let path = root.join("music");
        std::fs::create_dir_all(&path).unwrap();
        let kind = SourceKind::Local {
            path: path.display().to_string(),
        };
        Server::with(root, kind).await
    }

    async fn with(root: PathBuf, kind: SourceKind) -> Server {
        let source = Source {
            id: "s".into(),
            name: "Source".into(),
            kind,
            enabled: true,
        };
        let sources = Arc::new(SourcesManager::new(vec![source.clone()]).unwrap());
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
        let state = AppState::new(engine, library, sources.clone(), updater, root.clone());
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let base = format!("http://{}", listener.local_addr().unwrap());
        tokio::spawn(async move {
            axum::serve(listener, router(state)).await.unwrap();
        });
        Server {
            base,
            root,
            sources,
            source,
            http: reqwest::Client::new(),
        }
    }

    pub fn write(&self, rel: &str) {
        let path = self.root.join(rel);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(path, b"not audio").unwrap();
    }

    /// Stands a fake service in for the source.
    pub fn fake(&self, folders: &[(&str, Vec<BrowseEntry>)]) {
        let folders = folders
            .iter()
            .map(|(p, e)| (p.to_string(), e.clone()))
            .collect();
        let service = FakeService {
            source: self.source.clone(),
            folders,
            cover: None,
        };
        self.sources.set_backend("s", Arc::new(service));
    }

    /// Stands a fake service in whose every cover is at `url`.
    #[allow(dead_code)] // covers, for the #1138 tests
    pub fn covers_at(&self, url: &str) {
        let service = FakeService {
            source: self.source.clone(),
            folders: HashMap::new(),
            cover: Some(url.to_string()),
        };
        self.sources.set_backend("s", Arc::new(service));
    }

    /// The body of `GET route?key=value`, as it is.
    #[allow(dead_code)] // covers, for the #1138 tests
    pub async fn bytes(&self, route: &str, key: &str, value: &str) -> Vec<u8> {
        let url = format!("{}{route}", self.base);
        let res = self.http.get(url).query(&[(key, value)]).send().await;
        res.unwrap().bytes().await.unwrap().to_vec()
    }

    pub async fn post(&self, route: &str, body: Value) -> (u16, Value) {
        let url = format!("{}{route}", self.base);
        let res = self.http.post(url).json(&body).send().await.unwrap();
        let status = res.status().as_u16();
        (status, res.json().await.unwrap_or(Value::Null))
    }

    /// `GET route?key=value`, the status and the JSON answer.
    #[allow(dead_code)] // not used by the #1134 tests
    pub async fn get(&self, route: &str, key: &str, value: &str) -> (u16, Value) {
        let url = format!("{}{route}", self.base);
        let res = self.http.get(url).query(&[(key, value)]).send().await;
        let res = res.unwrap();
        let status = res.status().as_u16();
        (status, res.json().await.unwrap_or(Value::Null))
    }

    /// Posts a body as it is, the status of the answer.
    #[allow(dead_code)] // socket.io, for the #1139 tests
    pub async fn send(&self, route: &str, body: String) -> u16 {
        let url = format!("{}{route}", self.base);
        let res = self.http.post(url).body(body).send().await.unwrap();
        res.status().as_u16()
    }

    async fn queue(&self) -> Vec<Value> {
        let url = format!("{}/api/state", self.base);
        let state: Value = self
            .http
            .get(url)
            .send()
            .await
            .unwrap()
            .json()
            .await
            .unwrap();
        state["queue"].as_array().cloned().unwrap_or_default()
    }

    /// Last part of the address of each queued track.
    pub async fn queue_ids(&self) -> Vec<String> {
        ids_of(&self.queue().await)
    }

    /// Posts `uri` and waits for a queue of `len` tracks (the player is told
    /// asynchronously).
    pub async fn wait_queue(&self, route: &str, uri: &str, len: usize) -> Vec<Value> {
        let (status, body) = self.post(route, json!({ "uri": uri })).await;
        assert_eq!(status, 200, "{route} {uri}: {body}");
        let mut queue = self.queue().await;
        for _ in 0..100 {
            if queue.len() == len {
                break;
            }
            tokio::time::sleep(std::time::Duration::from_millis(50)).await;
            queue = self.queue().await;
        }
        queue
    }

    /// Posts `uri` to `route`: the queue must then be `ids`.
    pub async fn adds(&self, route: &str, uri: &str, ids: &[&str]) -> Vec<Value> {
        let (status, body) = self.post(route, json!({ "uri": uri })).await;
        assert_eq!(status, 200, "{route} {uri}: {body}");
        let mut queue = self.queue().await;
        for _ in 0..100 {
            if ids_of(&queue) == ids {
                break;
            }
            tokio::time::sleep(std::time::Duration::from_millis(50)).await;
            queue = self.queue().await;
        }
        assert_eq!(ids_of(&queue), ids, "{route} {uri}");
        queue
    }

    pub async fn plays(&self, uri: &str, ids: &[&str]) -> Vec<Value> {
        self.adds("/api/player/play", uri, ids).await
    }

    pub async fn refuses(&self, uri: &str, says: &str) {
        let (status, body) = self.post("/api/player/play", json!({ "uri": uri })).await;
        assert_eq!((status, &body["error"]), (400, &json!(says)), "{uri}");
    }
}

fn ids_of(queue: &[Value]) -> Vec<String> {
    queue
        .iter()
        .map(|t| {
            let uri = t["uri"].as_str().unwrap_or("");
            uri.rsplit('/').next().unwrap_or("").to_string()
        })
        .collect()
}

impl Drop for Server {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.root);
    }
}
