//! A MPD server over TCP on a small library, and a client of it (#1096).

#![allow(dead_code)] // each test binary uses its own part

use std::net::{Ipv4Addr, TcpListener, UdpSocket};
use std::sync::Arc;
use std::sync::atomic::{AtomicU32, Ordering};
use std::time::Duration;

use auris_core::{AudioFormat, Playlist, Source, Track};
use auris_library::{Library, UserBackup};
use auris_player::PlayerEngine;
use auris_sources::SourcesManager;
use auris_updater::{Updater, UpdaterConfig};
use auris_web::AppState;
use tokio::io::{
    AsyncBufReadExt, AsyncReadExt, AsyncWriteExt, BufReader, Lines, ReadHalf, WriteHalf,
};
use tokio::net::TcpStream;

/// A port of the loopback for the MPD server of a test, its own until dropped.
///
/// One that `bind(0)` gave and that was closed again can go to another test
/// before the server opens it: the clients then talk to the server of that
/// other test (#1121). So these are below the ports the systems give by
/// themselves, and the tests share them out: each holds the UDP port of the
/// same number.
pub struct Port {
    pub number: u16,
    _held: UdpSocket,
}

impl Port {
    pub fn take() -> Port {
        const FIRST: u32 = 20_000;
        const COUNT: u32 = 10_000;
        static NEXT: AtomicU32 = AtomicU32::new(0);
        // test programs that run together start far from each other
        let start = std::process::id().wrapping_mul(37);
        for _ in 0..COUNT {
            let next = start.wrapping_add(NEXT.fetch_add(1, Ordering::Relaxed));
            let number = (FIRST + next % COUNT) as u16;
            let addr = (Ipv4Addr::LOCALHOST, number);
            // the second refuses a port that another program listens on
            if let Ok(held) = UdpSocket::bind(addr)
                && TcpListener::bind(addr).is_ok()
            {
                return Port {
                    number,
                    _held: held,
                };
            }
        }
        panic!("no free port from {FIRST} on");
    }
}

/// Opens the MPD server of `state` on a port of its own.
pub fn open_mpd(state: &AppState) -> Port {
    let port = Port::take();
    state
        .mpd
        .listen_on((Ipv4Addr::LOCALHOST, port.number).into());
    state.apply_mpd(true);
    port
}

pub struct Server {
    pub state: AppState,
    pub port: u16,
    /// Folder of the source called "Music".
    pub music: std::path::PathBuf,
    pub source_id: String,
    root: std::path::PathBuf,
    /// Given back once the server is closed.
    _reserved: Port,
}

impl Drop for Server {
    fn drop(&mut self) {
        self.state.apply_mpd(false);
        let _ = std::fs::remove_dir_all(&self.root);
    }
}

fn unique_tmp() -> std::path::PathBuf {
    static SEQ: AtomicU32 = AtomicU32::new(0);
    let n = SEQ.fetch_add(1, Ordering::Relaxed);
    let nanos = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap()
        .as_nanos();
    std::env::temp_dir().join(format!("auris-mpd-{}-{nanos}-{n}", std::process::id()))
}

/// A server on an empty library.
pub fn server() -> Server {
    let root = unique_tmp();
    let music = root.join("music");
    std::fs::create_dir_all(&music).unwrap();
    let source = Source::new_local("Music", music.to_str().unwrap());
    let source_id = source.id.clone();
    let sources = Arc::new(SourcesManager::new(vec![source]).unwrap());
    let library = Arc::new(Library::open(&root.join("db"), sources.clone()).unwrap());
    let engine = PlayerEngine::start(sources.clone(), None, 50, false);
    let updater = Arc::new(Updater::new(UpdaterConfig {
        repo_owner: "mjcc30".into(),
        repo_name: "auris".into(),
        bin_name: "auris".into(),
        current_version: "0.1.0".into(),
        auto_check: false,
        ..Default::default()
    }));
    let state = AppState::new(engine, library, sources, updater, root.clone());
    let port = open_mpd(&state);
    Server {
        state,
        port: port.number,
        music,
        source_id,
        root,
        _reserved: port,
    }
}

impl Server {
    /// A track of the library, at `path` in the source.
    pub fn track(&self, path: &str) -> Track {
        let id = &self.source_id;
        let mut t = Track::new(format!("src://{id}/{path}"), id.clone());
        t.duration_secs = Some(20.0);
        t.format = Some(AudioFormat::Pcm {
            sample_rate: 44100,
            bits: 16,
            channels: 2,
            codec: None,
        });
        t.added_at = 1_700_000_000;
        t
    }

    pub fn add_to_library(&self, mut t: Track) {
        t.finalize_keys();
        self.state.library.upsert_track(&t).unwrap();
    }

    fn tagged(&self, path: &str, artist: &str, album: &str, title: &str, number: u32) -> Track {
        let mut t = self.track(path);
        t.artist = artist.into();
        t.album_artist = artist.into();
        t.album = album.into();
        t.title = title.into();
        t.track_number = Some(number);
        t
    }

    /// Two artists, three albums, five tracks, one of them beside a folder.
    pub fn fill(&self) {
        let mut t = self.tagged(
            "Alpha/First Light/01 Song 1.flac",
            "Alpha",
            "First Light",
            "Song 1",
            1,
        );
        t.year = Some(1999);
        t.genre = Some("Rock".into());
        t.disc_number = Some(1);
        self.add_to_library(t);
        let mut t = self.tagged(
            "Alpha/First Light/02 Song 2.flac",
            "Alpha",
            "First Light",
            "Song 2",
            2,
        );
        t.year = Some(1999);
        t.genre = Some("Rock".into());
        t.disc_number = Some(1);
        self.add_to_library(t);
        let mut t = self.tagged(
            "Alpha/Second Wind/01 Song 3.flac",
            "Alpha",
            "Second Wind",
            "Song 3",
            1,
        );
        t.year = Some(2000);
        t.genre = Some("Rock; Pop".into());
        self.add_to_library(t);
        let t = self.tagged(
            r#"Zed/Say Yes/01 Quote.flac"#,
            "Zed",
            r#"Say "Yes" \ No"#,
            "Two\nLines",
            1,
        );
        self.add_to_library(t);
        let t = self.tagged("Zed/loose.flac", "Zed", "Loose", "Loose Song", 7);
        self.add_to_library(t);
    }

    pub async fn client(&self) -> Client {
        Client::connect(self.port).await
    }
}

pub struct Client {
    lines: Lines<BufReader<ReadHalf<TcpStream>>>,
    wr: WriteHalf<TcpStream>,
}

impl Client {
    pub async fn connect(port: u16) -> Self {
        let sock = TcpStream::connect(("127.0.0.1", port)).await.unwrap();
        // closed without a TIME_WAIT: thousands of them, left by runs side by
        // side, make Windows refuse a later connection as "address in use"
        sock.set_zero_linger().unwrap();
        // not `into_split`: its write half says goodbye first when dropped
        let (rd, wr) = tokio::io::split(sock);
        let lines = BufReader::new(rd).lines();
        let mut c = Client { lines, wr };
        let hello = c.line().await.expect("greeting");
        assert!(hello.starts_with("OK MPD "), "{hello}");
        c
    }

    /// Leaves as an app does (FIN) and waits for the server to hang up.
    pub async fn leave(mut self) {
        self.wr.shutdown().await.unwrap();
        assert_eq!(self.line().await, None);
    }

    pub async fn send(&mut self, text: &str) {
        let text = format!("{text}\n");
        self.wr.write_all(text.as_bytes()).await.unwrap();
    }

    /// Next line, `None` when the server closed the connection.
    pub async fn line(&mut self) -> Option<String> {
        let next = tokio::time::timeout(Duration::from_secs(5), self.lines.next_line());
        next.await.expect("no answer in 5 s").ok().flatten()
    }

    /// Whether nothing comes for this long.
    pub async fn silent(&mut self, ms: u64) -> bool {
        let next = tokio::time::timeout(Duration::from_millis(ms), self.lines.next_line());
        next.await.is_err()
    }

    /// Lines up to the `OK` or `ACK` that ends an answer, which is the last.
    pub async fn answer(&mut self) -> Vec<String> {
        let mut out = Vec::new();
        loop {
            let line = self.line().await.expect("connection closed");
            let end = line == "OK" || line.starts_with("ACK ");
            out.push(line);
            if end {
                return out;
            }
        }
    }

    pub async fn run(&mut self, command: &str) -> Vec<String> {
        self.send(command).await;
        self.answer().await
    }

    /// The lines of an answer that must be `OK`.
    pub async fn ok(&mut self, command: &str) -> Vec<String> {
        let mut out = self.run(command).await;
        assert_eq!(out.pop().as_deref(), Some("OK"), "{command}: {out:?}");
        out
    }

    /// The `ACK` line of a command that must be refused.
    pub async fn ack(&mut self, command: &str) -> String {
        let out = self.run(command).await;
        let last = out.last().cloned().unwrap_or_default();
        assert!(last.starts_with("ACK "), "{command}: {out:?}");
        last
    }

    /// The lines of an answer that must be `OK`, and the bytes in it.
    pub async fn binary(&mut self, command: &str) -> (Vec<String>, Vec<u8>) {
        self.send(command).await;
        let (mut out, mut bytes) = (Vec::new(), Vec::new());
        loop {
            let line = self.line().await.expect("connection closed");
            if let Some(n) = line.strip_prefix("binary: ") {
                bytes = vec![0; n.parse::<usize>().unwrap() + 1];
                self.lines.get_mut().read_exact(&mut bytes).await.unwrap();
                assert_eq!(bytes.pop(), Some(b'\n'));
            }
            if line == "OK" {
                return (out, bytes);
            }
            assert!(!line.starts_with("ACK "), "{command}: {line}");
            out.push(line);
        }
    }

    /// Values of `key` in the answer to `command`.
    pub async fn values(&mut self, command: &str, key: &str) -> Vec<String> {
        values(&self.ok(command).await, key)
    }
}

/// Writes playlists as a restored backup does, with their dates.
pub fn restore_playlists(library: &Library, playlists: &[Playlist]) {
    let file = serde_json::to_vec(playlists).unwrap();
    let backup = UserBackup::read(&[("data/playlists.json".into(), file)]).unwrap();
    library.restore_user_data(backup).unwrap();
}

pub fn values(lines: &[String], key: &str) -> Vec<String> {
    let prefix = format!("{key}: ");
    lines
        .iter()
        .filter_map(|l| l.strip_prefix(&prefix))
        .map(str::to_string)
        .collect()
}
