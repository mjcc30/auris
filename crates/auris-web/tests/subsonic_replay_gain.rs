//! ReplayGain, size and bit rate of real files, from the scan to the answers
//! of the Subsonic API (#1090).
//!
//! `gain.*` were made with ffmpeg
//! (`-f lavfi -i sine=frequency=440:duration=0.2 -ar 48000 -ac 1`) and hold the
//! gains of `GAINS`: Vorbis comments in the FLAC, `TXXX` in the MP3, iTunes
//! atoms in the M4A, APEv2 (what mp3gain writes) after the ID3 tag of
//! `gain-ape.mp3`. `gain.opus` has the `R128_*` tags of RFC 7845.

use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Duration;

use auris_core::Source;
use auris_library::Library;
use auris_player::{PlayerEngine, ffmpeg::ffprobe_path};
use auris_sources::SourcesManager;
use auris_updater::{Updater, UpdaterConfig};
use auris_web::{AppState, router};
use serde_json::{Value, json};

struct Server {
    base: String,
    root: PathBuf,
    library: Arc<Library>,
}

impl Drop for Server {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.root);
    }
}

fn fixture(name: &str) -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../auris-player/tests/fixtures")
        .join(name)
}

impl Server {
    async fn start(files: &[&str]) -> Self {
        let root = std::env::temp_dir().join(format!("auris-subgain-{}", uuid::Uuid::new_v4()));
        let music = root.join("music");
        std::fs::create_dir_all(&music).unwrap();
        for file in files {
            std::fs::copy(fixture(file), music.join(file)).unwrap();
        }
        let mut src = Source::new_local("music", music.to_str().unwrap());
        src.id = "s".into();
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
        let server = Self {
            base,
            root,
            library,
        };
        server.scan().await;
        server
    }

    async fn scan(&self) {
        self.library.scan_source("s").unwrap();
        while self.library.scan_status().running {
            tokio::time::sleep(Duration::from_millis(20)).await;
        }
        let status = self.library.scan_status();
        assert_eq!(status.errors, 0, "{:?}", status.last_error);
    }

    async fn get(&self, method: &str, id: &str, format: &str) -> String {
        let url = format!("{}/rest/{method}?u=test&f={format}&id={id}", self.base);
        reqwest::get(url).await.unwrap().text().await.unwrap()
    }

    /// `getSong` of a file.
    async fn song(&self, file: &str) -> Value {
        let id = self
            .library
            .get_by_uri(&format!("src://s/{file}"))
            .unwrap()
            .id;
        let answer: Value = serde_json::from_str(&self.get("getSong", &id, "json").await).unwrap();
        answer["subsonic-response"]["song"].clone()
    }
}

fn gains() -> Value {
    json!({ "trackGain": -7.32, "albumGain": 1.5, "trackPeak": 0.988547, "albumPeak": 1.012345 })
}

#[tokio::test]
async fn the_gains_of_the_tags_reach_the_apps() {
    let files = ["gain-ape.mp3", "gain.flac", "gain.mp3", "gain.m4a"];
    let s = Server::start(&files).await;
    for file in files {
        let song = s.song(file).await;
        assert_eq!(song["title"], "Gain", "{file}");
        assert_eq!(song["replayGain"], gains(), "{file}");
    }
}

#[tokio::test]
async fn opus_tags_are_read_from_its_stream() {
    // symphonia has no Opus: skipped without the ffmpeg fallback (CI)
    if ffprobe_path().is_none() {
        return;
    }
    let s = Server::start(&["gain.opus"]).await;
    let song = s.song("gain.opus").await;
    // -3154 / 256 + 5 and -896 / 256 + 5
    let want = json!({ "trackGain": -7.3203125, "albumGain": 1.5 });
    assert_eq!(song["title"], "Gain");
    assert_eq!(song["artist"], "Gauge");
    assert_eq!(song["replayGain"], want);
}

#[tokio::test]
async fn a_song_without_gains_has_an_empty_object() {
    let s = Server::start(&["date.flac"]).await;
    // the specification wants the field on every song
    assert_eq!(s.song("date.flac").await["replayGain"], json!({}));
}

#[tokio::test]
async fn a_scan_gives_the_size_and_the_bit_rate() {
    let s = Server::start(&["gain.mp3", "gain.flac"]).await;
    for file in ["gain.mp3", "gain.flac"] {
        let size = std::fs::metadata(fixture(file)).unwrap().len();
        let song = s.song(file).await;
        assert_eq!(song["size"], size, "{file}");
        let track = s.library.get_by_uri(&format!("src://s/{file}")).unwrap();
        let kbps = size as f64 * 8.0 / track.duration_secs.unwrap() / 1000.0;
        assert_eq!(song["bitRate"], kbps as u64, "{file}");
    }
}

#[tokio::test]
async fn a_scan_completes_a_track_of_an_older_index() {
    let s = Server::start(&["gain.flac"]).await;
    let mut old = serde_json::to_value(s.library.tracks()[0].clone()).unwrap();
    old.as_object_mut().unwrap().remove("replay_gain");
    old["size_bytes"] = Value::Null;
    let old: auris_core::Track = serde_json::from_value(old).unwrap();
    s.library.upsert_track(&old).unwrap();
    let song = s.song("gain.flac").await;
    assert_eq!(song["replayGain"], json!({}));
    assert!(song.get("size").is_none(), "{song}");

    // the file did not change
    s.scan().await;
    let song = s.song("gain.flac").await;
    assert_eq!(song["id"], old.id);
    assert_eq!(song["replayGain"], gains());
    assert!(song["size"].is_u64(), "{song}");
}

#[tokio::test]
async fn in_xml_the_gains_are_a_child_element() {
    let s = Server::start(&["gain.flac"]).await;
    let id = s.library.tracks()[0].id.clone();
    let xml = s.get("getSong", &id, "xml").await;
    let want = "<replayGain albumGain=\"1.5\" albumPeak=\"1.012345\" trackGain=\"-7.32\" \
                trackPeak=\"0.988547\"></replayGain>";
    assert!(xml.contains(want), "{xml}");
}
