//! #1039: the message shown when a track cannot be opened or decoded, and the
//! log lines about the next track, name a link without its password and its
//! query, which can hold a signature or an address.

use std::fmt::{Debug, Write as _};
use std::io::{Read, Write};
use std::net::TcpListener;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use auris_core::{MutexExt, OutputMode, Track, WsEvent};
use auris_player::PlayerEngine;
use auris_sources::SourcesManager;
use tracing::field::{Field, Visit};
use tracing::span;

const MARKS: [&str; 3] = ["SECRETMARK", "198.51.100.7", "PASSMARK"];

/// What this process logs, debug lines included. The engine logs from its own
/// threads, so it is the global subscriber.
static LOG: Mutex<String> = Mutex::new(String::new());

struct LogAll;

impl tracing::Subscriber for LogAll {
    fn enabled(&self, m: &tracing::Metadata<'_>) -> bool {
        *m.level() <= tracing::Level::DEBUG
    }
    fn event(&self, event: &tracing::Event<'_>) {
        struct Line(String);
        impl Visit for Line {
            fn record_debug(&mut self, field: &Field, value: &dyn Debug) {
                let _ = write!(self.0, "{field}={value:?} ");
            }
        }
        let mut line = Line(String::new());
        event.record(&mut line);
        let mut log = LOG.lock_or_recover();
        log.push_str(&line.0);
        log.push('\n');
    }
    fn new_span(&self, _: &span::Attributes<'_>) -> span::Id {
        span::Id::from_u64(1)
    }
    fn record(&self, _: &span::Id, _: &span::Record<'_>) {}
    fn record_follows_from(&self, _: &span::Id, _: &span::Id) {}
    fn enter(&self, _: &span::Id) {}
    fn exit(&self, _: &span::Id) {}
}

/// 3 s of 16-bit mono sound at 8 kHz, with two clicks a second (120 BPM).
fn clicks() -> Vec<u8> {
    let data: Vec<u8> = (0..24_000)
        .flat_map(|i| (if i % 4_000 < 400 { 8_000i16 } else { 0 }).to_le_bytes())
        .collect();
    let mut v = b"RIFF".to_vec();
    v.extend_from_slice(&(36 + data.len() as u32).to_le_bytes());
    v.extend_from_slice(b"WAVEfmt ");
    v.extend_from_slice(&16u32.to_le_bytes());
    v.extend_from_slice(&1u16.to_le_bytes()); // PCM
    v.extend_from_slice(&1u16.to_le_bytes()); // mono
    v.extend_from_slice(&8_000u32.to_le_bytes());
    v.extend_from_slice(&16_000u32.to_le_bytes()); // byte rate
    v.extend_from_slice(&2u16.to_le_bytes()); // block align
    v.extend_from_slice(&16u16.to_le_bytes());
    v.extend_from_slice(b"data");
    v.extend_from_slice(&(data.len() as u32).to_le_bytes());
    v.extend_from_slice(&data);
    v
}

/// Waits until a log line holds `text`.
fn wait_log(text: &str) {
    let deadline = Instant::now() + Duration::from_secs(30);
    while !LOG.lock_or_recover().contains(text) {
        assert!(
            Instant::now() < deadline,
            "no {text} in: {}",
            LOG.lock_or_recover()
        );
        std::thread::sleep(Duration::from_millis(5));
    }
}

/// Serves `file` by ranges at every path of a local address, returned. The
/// second track opens only once it is prepared: it starts as soon as it is
/// open, and the engine then forgets a preparation still running.
fn serve(file: Vec<u8>) -> String {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let host = listener.local_addr().unwrap().to_string();
    std::thread::spawn(move || {
        for mut sock in listener.incoming().flatten() {
            let mut buf = [0u8; 8192];
            let n = sock.read(&mut buf).unwrap_or(0);
            let request = String::from_utf8_lossy(&buf[..n]).to_ascii_lowercase();
            if request.contains(" /b.wav") {
                wait_log("piste suivante prête");
            }
            let range = request.split_once("range: bytes=").map_or("", |(_, r)| r);
            let (from, to) = range
                .lines()
                .next()
                .and_then(|r| r.split_once('-'))
                .unwrap_or(("", ""));
            let last = file.len() - 1;
            let from = from.parse().unwrap_or(0).min(last);
            let to = to.trim().parse().unwrap_or(last).clamp(from, last);
            let _ = write!(
                sock,
                "HTTP/1.1 206 Partial Content\r\nContent-Range: bytes {from}-{to}/{}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                file.len(),
                to - from + 1
            );
            let _ = sock.write_all(&file[from..=to]);
        }
    });
    host
}

#[test]
fn the_log_about_the_next_track_keeps_its_link_private() {
    tracing::subscriber::set_global_default(LogAll).unwrap();
    let host = serve(clicks());
    let link = |name: &str| {
        format!("http://bob:PASSMARK@{host}/{name}.wav?ip=198.51.100.7&sig=SECRETMARK")
    };
    let sources = Arc::new(SourcesManager::new(vec![]).unwrap());
    let engine = PlayerEngine::start(sources, None, 100, false);
    engine.set_output_mode(OutputMode::Browser);
    // there is no source `web`: the preparation of the third track fails
    let queue = [link("a"), link("b"), format!("src://web/{}", link("c"))]
        .map(|uri| Track::new(uri, "http".into()));
    engine.play_queue(queue.to_vec(), 0);

    let wanted = [
        format!("préparation piste suivante #1 (http://{host}/b.wav)"),
        format!("piste suivante prête (http://{host}/b.wav)"),
        format!("pour http://{host}/a.wav"), // BPM
        format!("préchargement piste suivante #1 (http://{host}/b.wav)"),
        format!("préparation de src://web/http://{host}/c.wav échouée"),
    ];
    wait_log("échouée"); // the last line, once the second track plays
    assert_eq!(engine.state().queue_index, Some(1));
    // only the text is shortened: the BPM stays stored under the whole link
    assert!(engine.bpm_of(&link("a")).is_some());
    engine.stop();

    let log = LOG.lock_or_recover();
    for mark in MARKS {
        let lines: Vec<_> = log.lines().filter(|l| l.contains(mark)).collect();
        assert!(lines.is_empty(), "{mark} in: {lines:#?}");
    }
    for line in wanted {
        assert!(log.contains(&line), "no {line} in: {log}");
    }
}

/// The error message of the engine for the track `uri`.
fn message_for(uri: &str) -> String {
    let sources = Arc::new(SourcesManager::new(vec![]).unwrap());
    let engine = PlayerEngine::start(sources, None, 0, false);
    let mut events = engine.events.subscribe();
    engine.play_queue(vec![Track::new(uri.into(), "http".into())], 0);
    let deadline = Instant::now() + Duration::from_secs(20);
    loop {
        match events.try_recv() {
            Ok(WsEvent::Message { kind, message }) if kind == "error" => return message,
            Ok(_) => {}
            Err(_) => std::thread::sleep(Duration::from_millis(20)),
        }
        assert!(Instant::now() < deadline, "no error for this track");
    }
}

#[test]
fn a_failed_track_keeps_its_link_private() {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let host = listener.local_addr().unwrap();
    // `/open` is refused, `/decode` is a file without sound
    std::thread::spawn(move || {
        for mut sock in listener.incoming().flatten() {
            let mut buf = [0u8; 8192];
            let n = sock.read(&mut buf).unwrap_or(0);
            let answer = if String::from_utf8_lossy(&buf[..n]).contains(" /decode") {
                "206 Partial Content\r\nContent-Range: bytes 0-0/1\r\nContent-Length: 1\r\nConnection: close\r\n\r\nx"
            } else {
                "403 Forbidden\r\nContent-Length: 0\r\nConnection: close\r\n\r\n"
            };
            let _ = sock.write_all(format!("HTTP/1.1 {answer}").as_bytes());
        }
    });
    for step in ["open", "decode"] {
        let message = message_for(&format!(
            "http://bob:PASSMARK@{host}/{step}.mp3?ip=198.51.100.7&sig=SECRETMARK"
        ));
        for mark in MARKS {
            assert!(!message.contains(mark), "{mark} in: {message}");
        }
        let link = format!("http://{host}/{step}.mp3");
        assert!(message.contains(&link), "no {link} in: {message}");
    }
}
