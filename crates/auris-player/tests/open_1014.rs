//! #1014: a track still being opened is given up as soon as another one is asked
//! for, or on Stop. yt-dlp is a script that takes 2 s and notes that it ran. One
//! test only: the script is found through the environment of the process.

use std::io::{Read, Write};
use std::net::TcpListener;
use std::path::Path;
use std::sync::Arc;
use std::time::{Duration, Instant};

use auris_core::{OutputMode, PlayStatus, Track};
use auris_player::PlayerEngine;
use auris_sources::SourcesManager;

/// Serves 10 s of silence, by ranges, to every request.
fn serve() -> String {
    let data_len = 10 * 8_000 * 2u32;
    let mut wav = b"RIFF".to_vec();
    wav.extend_from_slice(&(36 + data_len).to_le_bytes());
    wav.extend_from_slice(b"WAVEfmt ");
    wav.extend_from_slice(&16u32.to_le_bytes());
    wav.extend_from_slice(&[1, 0, 1, 0]); // PCM, mono
    wav.extend_from_slice(&8_000u32.to_le_bytes());
    wav.extend_from_slice(&16_000u32.to_le_bytes());
    wav.extend_from_slice(&[2, 0, 16, 0]);
    wav.extend_from_slice(b"data");
    wav.extend_from_slice(&data_len.to_le_bytes());
    wav.resize(wav.len() + data_len as usize, 0);
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let host = listener.local_addr().unwrap().to_string();
    std::thread::spawn(move || {
        for mut client in listener.incoming().flatten() {
            let mut request = [0u8; 4096];
            let n = client.read(&mut request).unwrap_or(0);
            let request = String::from_utf8_lossy(&request[..n]).to_ascii_lowercase();
            let range = request.split_once("range: bytes=").map_or("", |(_, r)| r);
            let mut range = range.lines().next().unwrap_or("").split('-');
            let last = wav.len() - 1;
            let mut bound = |other| range.next().and_then(|n| n.parse().ok()).unwrap_or(other);
            let (from, to) = (bound(0).min(last), bound(last).min(last));
            let head = format!(
                "HTTP/1.1 206 Partial Content\r\nContent-Range: bytes {from}-{to}/{}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                wav.len(),
                to - from + 1
            );
            let _ = client.write_all(head.as_bytes());
            let _ = client.write_all(&wav[from..=to]);
        }
    });
    host
}

/// A yt-dlp that adds a line to `runs`, takes 2 s and gives this address.
fn slow_ytdlp(dir: &Path, runs: &Path, address: &str) -> std::path::PathBuf {
    let tool = dir.join("yt-dlp.cmd");
    let runs = runs.display();
    #[cfg(windows)]
    let body = format!(
        "@echo off\r\necho run>> \"{runs}\"\r\nping -n 3 127.0.0.1 > nul\r\necho 140^|wav^|{address}\r\n"
    );
    #[cfg(unix)]
    let body = format!("#!/bin/sh\necho run >> \"{runs}\"\nsleep 2\necho '140|wav|{address}'\n");
    std::fs::write(&tool, body).unwrap();
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(&tool, std::fs::Permissions::from_mode(0o755)).unwrap();
    }
    tool
}

fn wait_for(what: &str, limit: Duration, done: impl Fn() -> bool) -> Duration {
    let start = Instant::now();
    while !done() {
        assert!(start.elapsed() < limit, "{what}: not after {limit:?}");
        std::thread::sleep(Duration::from_millis(5));
    }
    start.elapsed()
}

#[test]
fn a_track_being_opened_is_given_up_1014() {
    let dir = std::env::temp_dir().join(format!("auris-open-1014-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let runs = dir.join("runs");
    let tool = slow_ytdlp(&dir, &runs, &format!("http://{}/a.wav", serve()));
    // SAFETY: no other thread of this process reads the environment yet
    unsafe { std::env::set_var("AURIS_YTDLP", &tool) };
    let extractions = || std::fs::read_to_string(&runs).map_or(0, |r| r.lines().count());

    let source = r#"{"id":"y","name":"YouTube","enabled":true,"kind":"youtube"}"#;
    let source = serde_json::from_str(source).unwrap();
    let sources = Arc::new(SourcesManager::new(vec![source]).unwrap());
    let engine = PlayerEngine::start(sources, None, 100, false);
    engine.set_output_mode(OutputMode::Browser);
    let _listener = engine.browser_tx.subscribe();
    let queue = (0..5)
        .map(|i| Track::new(format!("src://y/video/aaaaaaaaaa{i}"), i.to_string()))
        .collect();

    // five tracks asked for in 1 s: the first extraction runs, the last is needed
    engine.play_queue(queue, 0);
    for _ in 0..4 {
        std::thread::sleep(Duration::from_millis(250));
        engine.next();
    }
    wait_for("the last track", Duration::from_secs(15), || {
        let st = engine.state();
        st.queue_index == Some(4) && st.position_secs > 0.0
    });
    assert_eq!(extractions(), 2, "extractions for five tracks");

    // the next opening is stopped
    engine.play_uri("src://y/video/bbbbbbbbbbb");
    wait_for("a third extraction", Duration::from_secs(5), || {
        extractions() == 3
    });
    engine.stop();
    let answered = wait_for("Stop", Duration::from_secs(5), || {
        engine.state().status == PlayStatus::Stopped
    });
    let _ = std::fs::remove_dir_all(dir);
    assert!(answered < Duration::from_millis(200), "Stop: {answered:?}");
}
