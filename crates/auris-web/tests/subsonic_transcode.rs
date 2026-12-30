//! `/rest/stream` with `format`, `maxBitRate` and `timeOffset` (#1086). The
//! conversions need a real ffmpeg: without one, only the first test runs.

use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::Arc;
use std::time::Duration;

use auris_core::{Source, Track};
use auris_library::Library;
use auris_player::PlayerEngine;
use auris_player::ffmpeg::{ffmpeg_path, ffprobe_path};
use auris_sources::SourcesManager;
use auris_updater::{Updater, UpdaterConfig};
use auris_web::{AppState, router};
use tokio::sync::{RwLock, RwLockReadGuard};

/// The number of conversions at once is shared by the whole process: the test
/// that uses them all runs alone.
static CONVERSIONS: RwLock<()> = RwLock::const_new(());

struct Server {
    http: reqwest::Client,
    base: String,
    root: PathBuf,
    library: Arc<Library>,
}

impl Drop for Server {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.root);
    }
}

fn have_ffmpeg() -> bool {
    let have = ffmpeg_path().is_some() && ffprobe_path().is_some();
    if !have {
        eprintln!("skipped: no ffmpeg");
    }
    have
}

async fn shared() -> RwLockReadGuard<'static, ()> {
    CONVERSIONS.read().await
}

impl Server {
    async fn start() -> Self {
        let root = std::env::temp_dir().join(format!("auris-subconv-{}", uuid::Uuid::new_v4()));
        let music = root.join("music");
        std::fs::create_dir_all(&music).unwrap();
        let mut src = Source::new_local("local1", music.to_str().unwrap());
        src.id = "local1".into();
        let sources = Arc::new(SourcesManager::new(vec![src]).unwrap());
        let library = Arc::new(Library::open(&root.join("db"), sources.clone()).unwrap());
        let engine = PlayerEngine::start(sources.clone(), None, 80, false);
        let updater = Arc::new(Updater::new(UpdaterConfig {
            auto_check: false,
            ..Default::default()
        }));
        let state = AppState::new(engine, library.clone(), sources, updater, root.clone());
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let base = format!("http://{}", listener.local_addr().unwrap());
        tokio::spawn(async move {
            axum::serve(listener, router(state)).await.unwrap();
        });
        Self {
            http: reqwest::Client::new(),
            base,
            root,
            library,
        }
    }

    fn track(&self, uri: &str, secs: f64) -> String {
        let mut t = Track::new(uri.to_string(), "local1".into());
        t.duration_secs = Some(secs);
        self.library.upsert_track(&t).unwrap();
        t.id
    }

    /// A file of `secs` seconds of noise made by ffmpeg.
    fn file(&self, name: &str, secs: u32, codec: &[&str]) -> (String, Vec<u8>) {
        let path = self.root.join("music").join(name);
        let noise = format!("anoisesrc=r=44100:a=0.1:d={secs}");
        make(&path, &noise, codec);
        let id = self.track(&format!("src://local1/{name}"), secs.into());
        (id, std::fs::read(path).unwrap())
    }

    async fn stream(&self, id: &str, query: &str) -> reqwest::Response {
        let url = format!("{}/rest/stream?f=json&u=me&id={id}{query}", self.base);
        self.http.get(url).send().await.unwrap()
    }

    /// Asserts that `query` answers the file itself.
    async fn expect_original(&self, id: &str, query: &str, file: &[u8]) {
        let r = self.stream(id, query).await;
        assert_eq!(r.status(), 200, "{query}");
        assert_eq!(header(&r, "content-length"), Some(file.len().to_string()));
        assert_eq!(header(&r, "accept-ranges").as_deref(), Some("bytes"));
        assert!(r.bytes().await.unwrap() == file, "{query}");
    }

    /// Asserts that `query` answers `codec`, and returns its duration.
    async fn expect_converted(&self, id: &str, query: &str, codec: &str) -> f64 {
        let r = self.stream(id, query).await;
        assert_eq!(r.status(), 200, "{query}");
        assert_eq!(header(&r, "content-length"), None, "{query}");
        assert_eq!(header(&r, "accept-ranges"), None, "{query}");
        let content_type = match codec {
            "mp3" => "audio/mpeg",
            "opus" => "audio/ogg",
            _ => "audio/aac",
        };
        assert_eq!(header(&r, "content-type").as_deref(), Some(content_type));
        let path = self.root.join(format!("out-{}", uuid::Uuid::new_v4()));
        std::fs::write(&path, r.bytes().await.unwrap()).unwrap();
        let (found, secs) = probe(&path);
        assert_eq!(found, codec, "{query}");
        secs
    }
}

fn header(r: &reqwest::Response, name: &str) -> Option<String> {
    let value = r.headers().get(name)?;
    Some(value.to_str().unwrap().to_string())
}

fn make(path: &Path, input: &str, codec: &[&str]) {
    let status = Command::new(ffmpeg_path().unwrap())
        .args(["-v", "error", "-f", "lavfi", "-i", input, "-ac", "2"])
        .args(codec)
        .arg(path)
        .status()
        .unwrap();
    assert!(status.success());
}

/// Codec, and duration counted on the packets: a stream has no header for it.
fn probe(path: &Path) -> (String, f64) {
    let out = Command::new(ffprobe_path().unwrap())
        .args(["-v", "error", "-show_entries"])
        .args(["stream=codec_name:packet=duration_time", "-of", "json"])
        .arg(path)
        .output()
        .unwrap();
    let v: serde_json::Value = serde_json::from_slice(&out.stdout).unwrap();
    let packets = v["packets"].as_array().unwrap();
    let secs = |p: &serde_json::Value| p["duration_time"].as_str()?.parse::<f64>().ok();
    let codec = v["streams"][0]["codec_name"].as_str().unwrap().to_string();
    (codec, packets.iter().filter_map(secs).sum())
}

fn about(secs: f64, want: f64) {
    assert!((secs - want).abs() < 0.3, "{secs} s instead of {want} s");
}

/// Also what a server without ffmpeg does: the file cannot be converted.
#[tokio::test]
async fn a_file_that_cannot_be_converted_is_sent_as_it_is() {
    let _shared = shared().await;
    let s = Server::start().await;
    let junk = vec![7u8; 100_000];
    std::fs::write(s.root.join("music/a.flac"), &junk).unwrap();
    let id = s.track("src://local1/a.flac", 1.0);
    s.expect_original(&id, "&format=mp3", &junk).await;
    s.expect_original(&id, "&maxBitRate=64", &junk).await;
}

#[tokio::test]
async fn the_original_is_sent_unless_a_conversion_is_needed() {
    if !have_ffmpeg() {
        return;
    }
    let _shared = shared().await;
    let s = Server::start().await;
    let (flac, bytes) = s.file("a.flac", 12, &[]);
    for query in [
        "",
        "&format=raw",
        "&format=raw&maxBitRate=64&timeOffset=5",
        "&maxBitRate=0",
        "&maxBitRate=5000",
        "&maxBitRate=abc",
        "&format=nope",
        "&format=-i",
        // nothing asks for a conversion: the client has the whole file
        "&timeOffset=5",
    ] {
        s.expect_original(&flac, query, &bytes).await;
    }
    let (mp3, bytes) = s.file("b.mp3", 12, &["-b:a", "128k"]);
    for query in ["&format=mp3", "&format=MP3", "&maxBitRate=128"] {
        s.expect_original(&mp3, query, &bytes).await;
    }

    // `format=raw` still takes ranges
    let url = format!("{}/rest/stream?id={mp3}&format=raw", s.base);
    let r = s.http.get(&url).header("range", "bytes=0-").send().await;
    let r = r.unwrap();
    assert_eq!(r.status(), 206);
    assert!(r.bytes().await.unwrap() == bytes);
    // `download` never converts
    let url = format!(
        "{}/rest/download?id={mp3}&format=opus&maxBitRate=32",
        s.base
    );
    let r = s.http.get(&url).send().await.unwrap();
    assert!(r.bytes().await.unwrap() == bytes);
}

/// Apps send both: an app that cannot read FLAC asks for MP3, whatever the
/// bit rate of the file.
#[tokio::test]
async fn an_asked_format_is_honoured_under_the_bit_rate_limit() {
    if !have_ffmpeg() {
        return;
    }
    let _shared = shared().await;
    let s = Server::start().await;
    // silence: a FLAC of a few kb/s
    let path = s.root.join("music/quiet.flac");
    make(&path, "anullsrc=r=44100:d=12", &[]);
    let id = s.track("src://local1/quiet.flac", 12.0);
    let query = "&format=mp3&maxBitRate=192";
    about(s.expect_converted(&id, query, "mp3").await, 12.0);
    let bytes = std::fs::read(path).unwrap();
    s.expect_original(&id, "&maxBitRate=192", &bytes).await;
}

/// The picture of an MP3 is not sound: it does not count in the bit rate.
#[tokio::test]
async fn a_large_cover_does_not_make_a_file_too_big() {
    if !have_ffmpeg() {
        return;
    }
    let _shared = shared().await;
    let s = Server::start().await;
    let (id, mp3) = s.file("a.mp3", 12, &["-b:a", "128k"]);
    let cover = vec![9u8; 400_000];
    // an ID3v2 tag that only holds the picture
    let n = cover.len();
    let size = [n >> 21, n >> 14, n >> 7, n].map(|b| (b & 0x7f) as u8);
    let tagged = [&b"ID3\x03\0\0"[..], &size, &cover, &mp3].concat();
    std::fs::write(s.root.join("music/a.mp3"), &tagged).unwrap();
    s.library.put_cover(&id, &cover).unwrap();
    s.expect_original(&id, "&maxBitRate=128", &tagged).await;
}

#[tokio::test]
async fn a_stream_is_converted_from_the_asked_position() {
    if !have_ffmpeg() {
        return;
    }
    let _shared = shared().await;
    let s = Server::start().await;
    let (id, _) = s.file("a.flac", 12, &[]);
    for codec in ["mp3", "opus", "aac"] {
        let query = format!("&format={codec}&maxBitRate=96");
        about(s.expect_converted(&id, &query, codec).await, 12.0);
        let query = format!("{query}&timeOffset=10");
        about(s.expect_converted(&id, &query, codec).await, 2.0);
    }
    // the limit alone, and with a format we do not have
    s.expect_converted(&id, "&maxBitRate=96", "mp3").await;
    s.expect_converted(&id, "&format=wma&maxBitRate=96", "mp3")
        .await;
    // the file respects the limit, but cannot start in the middle
    let query = "&maxBitRate=5000&timeOffset=10";
    about(s.expect_converted(&id, query, "mp3").await, 2.0);

    let r = s.stream(&id, "&format=opus&timeOffset=12").await;
    let r: serde_json::Value = r.json().await.unwrap();
    assert_eq!(r["subsonic-response"]["status"], "failed");
}

/// A share or a web server: ffmpeg cannot open it itself. The index of this
/// M4A is at its end, so it can only be read by jumping in the file.
#[tokio::test]
async fn a_remote_file_is_converted_too() {
    if !have_ffmpeg() {
        return;
    }
    let _shared = shared().await;
    let s = Server::start().await;
    let (local, bytes) = s.file("a.m4a", 12, &["-c:a", "alac"]);
    let remote = format!("{}/rest/download?id={local}&x=a.m4a", s.base);
    let id = s.track(&remote, 12.0);
    let query = "&format=mp3&maxBitRate=64";
    about(s.expect_converted(&id, query, "mp3").await, 12.0);
    let query = "&format=opus&timeOffset=10";
    about(s.expect_converted(&id, query, "opus").await, 2.0);
    s.expect_original(&id, "&format=raw", &bytes).await;
}

fn is_mp3(r: &reqwest::Response) -> bool {
    header(r, "content-type").as_deref() == Some("audio/mpeg")
}

/// Asks for more conversions than there can be places, and reads none: the ones
/// that got a place, and the answers of the others. All at once: a client that
/// reads nothing lends its place after 10 s, and a busy machine can need longer
/// than that to start them one after the other (#1108).
async fn take_every_place(
    s: &Server,
    id: &str,
    query: &str,
) -> (Vec<reqwest::Response>, Vec<reqwest::Response>) {
    let asked = (0..9).map(|_| s.stream(id, query));
    let answers = futures_util::future::join_all(asked).await;
    let (converted, others): (Vec<_>, Vec<_>) = answers.into_iter().partition(is_mp3);
    assert!(!others.is_empty(), "no limit");
    assert!(converted.len() >= 2, "only {} free places", converted.len());
    (converted, others)
}

/// Above the limit a client gets the original, and a client that leaves gives
/// its place back.
#[tokio::test]
async fn conversions_at_once_are_limited() {
    if !have_ffmpeg() {
        return;
    }
    let _alone = CONVERSIONS.write().await;
    let s = Server::start().await;
    // hours of silence: small to make, long to convert
    let path = s.root.join("music/long.flac");
    make(&path, "anullsrc=r=44100:d=5000", &[]);
    let id = s.track("src://local1/long.flac", 5_000.0);
    let (listeners, others) = take_every_place(&s, &id, "&format=mp3").await;
    let file = std::fs::metadata(&path).unwrap().len();
    for whole in &others {
        assert_eq!(whole.status(), 200);
        assert_eq!(header(whole, "content-length"), Some(file.to_string()));
    }
    let places = listeners.len();
    drop((listeners, others));
    tokio::time::sleep(Duration::from_secs(1)).await;

    let (listeners, others) = take_every_place(&s, &id, "&format=mp3&timeOffset=60").await;
    assert_eq!(listeners.len(), places, "a client that left kept its place");
    for middle in &others {
        // the original would be the wrong music
        assert_eq!(middle.status(), 503);
    }
}

/// The ffmpeg of a client on pause works no more: another client takes the
/// place, and the song goes on where it was when the first one reads again.
#[tokio::test]
async fn a_client_on_pause_lends_its_place() {
    if !have_ffmpeg() {
        return;
    }
    let _alone = CONVERSIONS.write().await;
    let s = Server::start().await;
    // 24 MB once converted: more than the sockets hold
    let path = s.root.join("music/long.flac");
    make(&path, "anullsrc=r=44100:d=600", &[]);
    let id = s.track("src://local1/long.flac", 600.0);
    let query = "&format=mp3&maxBitRate=320";
    let (mut paused, _) = take_every_place(&s, &id, query).await;
    tokio::time::sleep(Duration::from_secs(8)).await;

    let playing = s.stream(&id, query).await;
    assert!(is_mp3(&playing), "no place while the others are on pause");
    let whole = playing.bytes().await.unwrap();
    assert!(whole.len() > 23_000_000, "{}", whole.len());
    let resumed = paused.remove(0).bytes().await.unwrap();
    assert!(resumed == whole, "{} of {}", resumed.len(), whole.len());
}
