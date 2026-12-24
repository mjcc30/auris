//! #1039: the message shown when a track cannot be opened or decoded names
//! its link without the query, which can hold a signature or an address.

use std::io::{Read, Write};
use std::net::TcpListener;
use std::sync::Arc;
use std::time::{Duration, Instant};

use auris_core::{Track, WsEvent};
use auris_player::PlayerEngine;
use auris_sources::SourcesManager;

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
        for mark in ["SECRETMARK", "198.51.100.7", "PASSMARK"] {
            assert!(!message.contains(mark), "{mark} in: {message}");
        }
        let link = format!("http://{host}/{step}.mp3");
        assert!(message.contains(&link), "no {link} in: {message}");
    }
}
