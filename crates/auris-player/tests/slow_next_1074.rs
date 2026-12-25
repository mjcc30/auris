//! #1074: a track that ends before the length it announced, after a jump, and
//! a next one slow to open: the sound already sent hides the opening.

use std::io::{Read, Write};
use std::net::TcpListener;
use std::sync::Arc;
use std::time::{Duration, Instant};

use auris_core::{BrowserFrame, OutputMode, Track};
use auris_player::PlayerEngine;
use auris_sources::SourcesManager;
use tokio::sync::broadcast::error::TryRecvError;

const RATE: u32 = 44_100;
/// More than what is sent ahead of the listener (2 s), less than that and what
/// the decoder holds (4.5 s).
const OPENING: Duration = Duration::from_secs(3);

/// Stereo WAV of a constant level; its header announces `extra` more seconds.
fn wav(level: i16, secs: u32, extra: u32) -> Vec<u8> {
    let data_len = (secs + extra) * RATE * 4;
    let mut v = b"RIFF".to_vec();
    v.extend_from_slice(&(36 + data_len).to_le_bytes());
    v.extend_from_slice(b"WAVEfmt ");
    v.extend_from_slice(&16u32.to_le_bytes());
    v.extend_from_slice(&1u16.to_le_bytes()); // PCM
    v.extend_from_slice(&2u16.to_le_bytes());
    v.extend_from_slice(&RATE.to_le_bytes());
    v.extend_from_slice(&(RATE * 4).to_le_bytes());
    v.extend_from_slice(&4u16.to_le_bytes());
    v.extend_from_slice(&16u16.to_le_bytes());
    v.extend_from_slice(b"data");
    v.extend_from_slice(&data_len.to_le_bytes());
    v.extend(level.to_le_bytes().repeat((secs * RATE * 2) as usize));
    v
}

/// Serves `a.wav` and `b.wav` by ranges; `b.wav` answers its first request late.
fn serve(a: Vec<u8>, b: Vec<u8>) -> String {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let host = listener.local_addr().unwrap().to_string();
    std::thread::spawn(move || {
        let mut late = Some(OPENING);
        for mut sock in listener.incoming().flatten() {
            let mut buf = [0u8; 8192];
            let n = sock.read(&mut buf).unwrap_or(0);
            let request = String::from_utf8_lossy(&buf[..n]).to_ascii_lowercase();
            let file = if request.contains(" /b.wav") {
                std::thread::sleep(late.take().unwrap_or_default());
                &b
            } else {
                &a
            };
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
fn a_next_track_slow_to_open_leaves_no_silence_1074() {
    let host = serve(wav(8_000, 20, 2), wav(16_000, 5, 0));
    let sources = Arc::new(SourcesManager::new(vec![]).unwrap());
    let engine = PlayerEngine::start(sources, None, 100, false);
    engine.set_output_mode(OutputMode::Browser);
    let mut rx = engine.browser_tx.subscribe();
    let queue = ["a", "b"].map(|n| Track::new(format!("http://{host}/{n}.wav"), n.into()));
    engine.play_queue(queue.to_vec(), 0);

    let deadline = Instant::now() + Duration::from_secs(40);
    let mut jumped = false;
    let mut heard_last = None;
    loop {
        assert!(Instant::now() < deadline, "the next track never started");
        match rx.try_recv() {
            Ok(BrowserFrame::Pcm(s)) if s[0] < 0.4 => {
                heard_last = Some(Instant::now());
                if !jumped {
                    engine.seek(13.0);
                    jumped = true;
                }
            }
            Ok(BrowserFrame::Pcm(_)) => break,
            Err(TryRecvError::Lagged(n)) => panic!("{n} pieces lost by the test"),
            _ => std::thread::sleep(Duration::from_millis(2)),
        }
    }
    let silence = heard_last.expect("the first track never played").elapsed();
    engine.stop();
    assert!(silence < Duration::from_millis(600), "{silence:?}");
}
