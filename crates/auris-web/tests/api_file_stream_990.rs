//! `/rest/stream`, `/rest/download` and share links send a file piece by
//! piece (#990). Memory cannot be asserted here: what is asserted is the
//! answer (status, headers, bytes) and what only a streaming server does.

use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::Duration;

use auris_core::{MatchOverrides, ShareKind, Source, Track};
use auris_library::Library;
use auris_player::PlayerEngine;
use auris_sources::SourcesManager;
use auris_updater::{Updater, UpdaterConfig};
use auris_web::{AppState, router};

/// Several times the piece the server reads at once.
const LEN: usize = 1_000_003;
/// Far more than the sockets can hold: the server is still reading it.
const BIG: usize = 32 * 1024 * 1024;

fn unique_tmp() -> PathBuf {
    static SEQ: AtomicU64 = AtomicU64::new(0);
    let n = SEQ.fetch_add(1, Ordering::Relaxed);
    let nanos = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap()
        .as_nanos();
    std::env::temp_dir().join(format!("auris-990-{}-{nanos}-{n}", std::process::id()))
}

/// Bytes whose period divides no piece size, so a shifted piece shows.
fn pattern(len: usize) -> Vec<u8> {
    (0..len).map(|i| (i % 251) as u8).collect()
}

struct Server {
    base: String,
    music: PathBuf,
    library: Arc<Library>,
    sources: Arc<SourcesManager>,
    http: reqwest::Client,
}

impl Drop for Server {
    /// The music files are large: they do not stay in the temporary folder.
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.music);
    }
}

/// The server runs on its own single-threaded runtime: anything that blocks
/// its only async thread blocks every request.
fn spawn_server(extra: Vec<Source>) -> Server {
    let root = unique_tmp();
    let music = root.join("music");
    std::fs::create_dir_all(&music).unwrap();
    let mut local = Source::new_local("local1", music.to_str().unwrap());
    local.id = "local1".into(); // the URIs of the tests name it
    let mut all = vec![local];
    all.extend(extra);
    let sources = Arc::new(SourcesManager::new(all).unwrap());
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
    let state = AppState::new(engine, library.clone(), sources.clone(), updater, root);
    let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    listener.set_nonblocking(true).unwrap();
    let addr = listener.local_addr().unwrap();
    std::thread::spawn(move || {
        let rt = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .unwrap();
        rt.block_on(async move {
            let listener = tokio::net::TcpListener::from_std(listener).unwrap();
            axum::serve(listener, router(state)).await.unwrap();
        });
    });
    Server {
        base: format!("http://{addr}"),
        music,
        library,
        sources,
        http: reqwest::Client::builder()
            .timeout(Duration::from_secs(60))
            .build()
            .unwrap(),
    }
}

impl Server {
    /// Records a track of `uri` and returns its id.
    fn track(&self, uri: &str) -> String {
        let t = Track::new(uri.to_string(), "local1".into());
        self.library.upsert_track(&t).unwrap();
        t.id
    }

    /// A file of the music folder, recorded as a track.
    fn file(&self, name: &str, bytes: &[u8]) -> String {
        std::fs::write(self.music.join(name), bytes).unwrap();
        self.track(&format!("src://local1/{name}"))
    }

    fn rest(&self, method: &str, id: &str) -> String {
        format!("{}/rest/{method}?f=json&u=a&p=a&id={id}", self.base)
    }

    fn share(&self, id: &str) -> String {
        let share = self
            .library
            .create_share(ShareKind::Track, id, "t", None)
            .unwrap();
        format!("{}/share/{}/stream", self.base, share.token)
    }

    async fn get(&self, url: &str, range: Option<&str>) -> reqwest::Response {
        let mut req = self.http.get(url);
        if let Some(range) = range {
            req = req.header("range", range);
        }
        req.send().await.unwrap()
    }
}

fn header<'a>(r: &'a reqwest::Response, name: &str) -> Option<&'a str> {
    r.headers().get(name).map(|v| v.to_str().unwrap())
}

/// Asserts that `url` answers the whole file, or the part `range` asks for.
async fn expect_part(
    s: &Server,
    url: &str,
    data: &[u8],
    range: &str,
    want: std::ops::Range<usize>,
) {
    let r = s.get(url, Some(range)).await;
    assert_eq!(r.status(), 206, "{range}");
    assert_eq!(header(&r, "accept-ranges"), Some("bytes"), "{range}");
    let content_range = format!("bytes {}-{}/{}", want.start, want.end - 1, data.len());
    assert_eq!(
        header(&r, "content-range"),
        Some(content_range.as_str()),
        "{range}"
    );
    let length = want.len().to_string();
    assert_eq!(
        header(&r, "content-length"),
        Some(length.as_str()),
        "{range}"
    );
    assert!(
        r.bytes().await.unwrap() == data[want],
        "{range}: wrong bytes"
    );
}

#[tokio::test]
async fn a_subsonic_app_gets_the_file_and_its_ranges() {
    let s = spawn_server(Vec::new());
    let data = pattern(LEN);
    let id = s.file("a.wav", &data);
    for method in ["stream", "download"] {
        let url = s.rest(method, &id);
        let r = s.get(&url, None).await;
        assert_eq!(r.status(), 200);
        assert_eq!(header(&r, "content-type"), Some("audio/wav"));
        assert_eq!(header(&r, "accept-ranges"), Some("bytes"));
        assert_eq!(header(&r, "content-length"), Some("1000003"));
        assert_eq!(header(&r, "content-range"), None);
        assert!(r.bytes().await.unwrap() == data, "{method}: wrong bytes");

        expect_part(&s, &url, &data, "bytes=0-", 0..LEN).await;
        expect_part(&s, &url, &data, "bytes=0-0", 0..1).await;
        expect_part(&s, &url, &data, "bytes=262000-600000", 262_000..600_001).await;
        expect_part(&s, &url, &data, "bytes=1000002-", LEN - 1..LEN).await;
        expect_part(&s, &url, &data, "bytes=-100", LEN - 100..LEN).await;
        expect_part(&s, &url, &data, "bytes=999000-2000000", 999_000..LEN).await;

        let r = s.get(&url, Some("bytes=1000003-")).await;
        assert_eq!(r.status(), 416);
        assert_eq!(header(&r, "content-range"), Some("bytes */1000003"));
        assert_eq!(header(&r, "content-length"), Some("0"));
        assert!(r.bytes().await.unwrap().is_empty());

        let r = s.http.head(&url).send().await.unwrap();
        assert_eq!(r.status(), 200);
        assert_eq!(header(&r, "content-length"), Some("1000003"));
        assert_eq!(header(&r, "accept-ranges"), Some("bytes"));
    }
}

#[tokio::test]
async fn a_share_link_gets_the_file_and_its_ranges_1066() {
    let s = spawn_server(Vec::new());
    let data = pattern(LEN);
    let url = s.share(&s.file("a.flac", &data));
    let r = s.get(&url, None).await;
    assert_eq!(r.status(), 200);
    assert_eq!(header(&r, "content-type"), Some("audio/flac"));
    assert_eq!(header(&r, "content-length"), Some("1000003"));
    assert_eq!(header(&r, "accept-ranges"), Some("bytes"));
    assert!(r.bytes().await.unwrap() == data, "wrong bytes");
    expect_part(&s, &url, &data, "bytes=262000-600000", 262_000..600_001).await;
    expect_part(&s, &url, &data, "bytes=1000002-", LEN - 1..LEN).await;
    let r = s.http.head(&url).send().await.unwrap();
    assert_eq!(header(&r, "content-length"), Some("1000003"));
}

#[tokio::test]
async fn an_empty_file_is_an_empty_answer() {
    let s = spawn_server(Vec::new());
    let id = s.file("empty.wav", b"");
    let r = s.get(&s.rest("stream", &id), None).await;
    assert_eq!(r.status(), 200);
    assert_eq!(header(&r, "content-length"), Some("0"));
    assert!(r.bytes().await.unwrap().is_empty());
}

#[tokio::test]
async fn a_missing_file_or_one_outside_the_folder_is_refused() {
    let s = spawn_server(Vec::new());
    std::fs::write(s.music.join("../outside.wav"), b"secret").unwrap();
    for uri in ["src://local1/gone.wav", "src://local1/../outside.wav"] {
        let id = s.track(uri);
        let r = s.get(&s.rest("stream", &id), None).await;
        let body: serde_json::Value = r.json().await.unwrap();
        assert_eq!(body["subsonic-response"]["error"]["code"], 70, "{uri}");
        let r = s.get(&s.share(&id), None).await;
        assert!(!r.status().is_success(), "{uri}: {}", r.status());
    }
}

#[tokio::test]
async fn a_file_inside_an_archive_keeps_its_ranges() {
    let s = spawn_server(Vec::new());
    let data = pattern(LEN);
    let mut zip = zip::ZipWriter::new(std::fs::File::create(s.music.join("album.zip")).unwrap());
    for (name, method) in [
        ("stored.wav", zip::CompressionMethod::Stored),
        ("deflated.wav", zip::CompressionMethod::Deflated),
    ] {
        let options: zip::write::FileOptions<'_, '_, ()> =
            zip::write::FileOptions::default().compression_method(method);
        zip.start_file(name, options).unwrap();
        zip.write_all(&data).unwrap();
    }
    zip.finish().unwrap();
    for name in ["stored.wav", "deflated.wav"] {
        let url = s.rest(
            "stream",
            &s.track(&format!("src://local1/album.zip/{name}")),
        );
        let r = s.get(&url, None).await;
        assert_eq!(header(&r, "content-length"), Some("1000003"), "{name}");
        assert!(r.bytes().await.unwrap() == data, "{name}: wrong bytes");
        expect_part(&s, &url, &data, "bytes=700000-700099", 700_000..700_100).await;
        expect_part(&s, &url, &data, "bytes=-10", LEN - 10..LEN).await;
    }
}

/// The answer announced a length the file no longer has: the client must see
/// a broken transfer, not a shorter file. Only a server that has not read the
/// whole file in memory can notice.
#[tokio::test]
async fn a_file_cut_while_it_is_sent_breaks_the_transfer() {
    let s = spawn_server(Vec::new());
    let id = s.file("big.wav", &pattern(BIG));
    let r = s.get(&s.rest("stream", &id), None).await;
    assert_eq!(r.status(), 200);
    std::fs::OpenOptions::new()
        .write(true)
        .open(s.music.join("big.wav"))
        .unwrap()
        .set_len(1000)
        .unwrap();
    let body = r.bytes().await;
    assert!(body.is_err(), "got {} bytes", body.unwrap().len());
}

/// Whether someone, this process included, still holds `path` open.
#[cfg(any(windows, target_os = "linux"))]
fn is_open(path: &Path) -> bool {
    #[cfg(windows)]
    {
        use std::os::windows::fs::OpenOptionsExt;
        // no sharing: refused while any other handle is open
        std::fs::OpenOptions::new()
            .read(true)
            .share_mode(0)
            .open(path)
            .is_err()
    }
    #[cfg(target_os = "linux")]
    {
        let path = path.canonicalize().unwrap();
        std::fs::read_dir("/proc/self/fd")
            .unwrap()
            .flatten()
            .any(|fd| std::fs::read_link(fd.path()).is_ok_and(|target| target == path))
    }
}

#[cfg(any(windows, target_os = "linux"))]
#[tokio::test]
async fn a_client_that_leaves_frees_the_file() {
    let s = spawn_server(Vec::new());
    let id = s.file("big.wav", &pattern(BIG));
    let path = s.music.join("big.wav");
    let r = s.get(&s.rest("stream", &id), None).await;
    assert_eq!(r.status(), 200);
    drop(r);
    for _ in 0..200 {
        if !is_open(&path) {
            return;
        }
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    panic!("the file is still open 10 s after the client left");
}

/// A hung share: opening a pipe with no writer never returns.
#[cfg(target_os = "linux")]
#[tokio::test]
async fn a_file_that_never_opens_does_not_stall_the_server() {
    let s = spawn_server(Vec::new());
    let pipe = s.music.join("hung.wav");
    let mut mkfifo = std::process::Command::new("mkfifo");
    assert!(mkfifo.arg(&pipe).status().unwrap().success());
    let (id, other) = (s.track("src://local1/hung.wav"), s.rest("ping", "none"));
    let (export, lyrics) = ("export?uri=src://local1/hung.wav", format!("lyrics/{id}"));
    let api = |path: &str| format!("{}/api/{path}", s.base); // #1011
    for hung in [s.rest("stream", &id), api(export), api(&lyrics)] {
        let (stuck, pipe) = (tokio::spawn(s.http.get(&hung).send()), pipe.clone());
        tokio::time::sleep(Duration::from_millis(500)).await;
        let answered = tokio::time::timeout(Duration::from_secs(5), s.get(&other, None)).await;
        let writer = std::thread::spawn(move || drop(std::fs::File::create(pipe))); // releases it
        assert!(answered.is_ok(), "{hung}: the server stopped answering");
        let _ = (writer.join().unwrap(), stuck.await);
    }
}

/// Match memory that knows the copy of two Spotify tracks, so that opening
/// them reads nothing on the internet.
struct Chosen([(&'static str, &'static str); 2]);

impl MatchOverrides for Chosen {
    fn get(&self, key: &str) -> Option<String> {
        let chosen = self.0.iter().find(|(track, _)| *track == key);
        chosen.map(|(_, copy)| copy.to_string())
    }
    fn set(&self, _key: &str, _chosen: &str) -> auris_core::Result<()> {
        Ok(())
    }
    fn remove(&self, _key: &str) -> auris_core::Result<bool> {
        Ok(false)
    }
}

/// One Spotify track is opened at a time (#832): an app that skips a track
/// still being opened must not make the next one wait for it.
#[tokio::test]
async fn a_client_that_leaves_stops_the_opening_of_its_track() {
    const SLOW: &str = "spotify:track:0000000000000000000000";
    const NEXT: &str = "spotify:track:1111111111111111111111";
    // a Qobuz that takes the login and never answers it
    let qobuz = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let api = format!("http://{}", qobuz.local_addr().unwrap());
    let (asked, login) = tokio::sync::oneshot::channel();
    std::thread::spawn(move || {
        let connection = qobuz.accept();
        let _ = asked.send(());
        // held open until the test process ends
        std::thread::park();
        drop(connection);
    });
    let kind = serde_json::json!({
        "kind": "qobuz", "user": "u", "password": "p",
        "app_id": "1", "app_secret": "s", "api_base": api,
    });
    let source = Source {
        id: "qz".into(),
        name: "Qobuz".into(),
        kind: serde_json::from_value(kind).unwrap(),
        enabled: true,
    };
    let s = spawn_server(vec![source]);
    let chosen: Arc<dyn MatchOverrides> = Arc::new(Chosen([
        (SLOW, "src://qz/track/1"),
        (NEXT, "src://local1/next.wav"),
    ]));
    // after `Library::open`, which installs its own
    s.sources.set_match_overrides(&chosen);
    std::fs::write(s.music.join("next.wav"), pattern(1000)).unwrap();

    let slow = s.rest("stream", &s.track(SLOW));
    let http = s.http.clone();
    let skipped = tokio::spawn(async move { http.get(slow).send().await });
    login.await.unwrap();
    // the app leaves: its connection closes with the request
    skipped.abort();

    let url = s.rest("stream", &s.track(NEXT));
    // shorter than the 30 s the Qobuz client waits for its answer
    let next = tokio::time::timeout(Duration::from_secs(10), s.get(&url, None)).await;
    let next = next.expect("the next track waits for the one the client left");
    assert_eq!(next.status(), 200);
    assert!(next.bytes().await.unwrap() == pattern(1000), "wrong bytes");
}

/// Some servers answer `200` and the whole file to any request: only a read
/// from the start of the file works there.
#[tokio::test]
async fn a_server_that_ignores_range_still_gives_parts() {
    // past the read-ahead of the HTTP reader, so a late range is checked too
    let data = pattern(3 * LEN);
    let origin = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let url = format!("http://{}/a.wav", origin.local_addr().unwrap());
    let body = data.clone();
    std::thread::spawn(move || {
        for connection in origin.incoming() {
            let Ok(mut connection) = connection else {
                break;
            };
            let body = body.clone();
            std::thread::spawn(move || {
                let mut request = [0; 4096];
                let _ = connection.read(&mut request);
                let head = format!(
                    "HTTP/1.1 200 OK\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                    body.len()
                );
                let _ = connection.write_all(head.as_bytes());
                let _ = connection.write_all(&body);
            });
        }
    });
    let s = spawn_server(Vec::new());
    let url = s.rest("stream", &s.track(&url));
    let r = s.get(&url, None).await;
    assert_eq!(r.status(), 200);
    assert!(r.bytes().await.unwrap() == data, "wrong bytes");
    let len = data.len();
    expect_part(&s, &url, &data, "bytes=100-199", 100..200).await;
    expect_part(
        &s,
        &url,
        &data,
        "bytes=2000000-2000099",
        2_000_000..2_000_100,
    )
    .await;
    expect_part(&s, &url, &data, "bytes=-100", len - 100..len).await;
}

/// A radio has no end: it is relayed as it comes, without a length.
#[tokio::test]
async fn a_live_stream_answers_at_once_without_a_length() {
    let radio = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let url = format!("http://{}/live.mp3", radio.local_addr().unwrap());
    std::thread::spawn(move || {
        for connection in radio.incoming() {
            let Ok(mut connection) = connection else {
                break;
            };
            std::thread::spawn(move || {
                let mut request = [0; 4096];
                let _ = connection.read(&mut request);
                let head = "HTTP/1.1 200 OK\r\nicy-name: test\r\nContent-Type: audio/mpeg\r\n\
                            Connection: close\r\n\r\n";
                let _ = connection.write_all(head.as_bytes());
                while connection.write_all(&[7; 4096]).is_ok() {
                    std::thread::sleep(Duration::from_millis(5));
                }
            });
        }
    });
    let source = Source::new_radio("Live", &url);
    let uri = format!("src://{}/live.mp3", source.id);
    let s = spawn_server(vec![source]);
    let url = s.rest("stream", &s.track(&uri));
    let answer = tokio::time::timeout(Duration::from_secs(20), s.get(&url, Some("bytes=0-")));
    let mut r = answer.await.expect("no answer for a live stream");
    assert_eq!(r.status(), 200);
    assert_eq!(header(&r, "content-length"), None);
    assert_eq!(header(&r, "content-type"), Some("audio/mpeg"));
    let first = tokio::time::timeout(Duration::from_secs(20), r.chunk());
    let first = first.await.expect("no byte of the live stream").unwrap();
    assert!(first.is_some_and(|piece| piece.iter().all(|b| *b == 7)));
}
