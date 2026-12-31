//! Web radios whose address is an HLS playlist (#1145). The playlist has a size,
//! so it opened as a file: its length was then measured by decoding it to its
//! end, which a radio never reaches. Skipped without ffmpeg and ffprobe.

use std::io::{Read, Write};
use std::net::{TcpListener, TcpStream};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{Duration, Instant};

use auris_core::{BrowserFrame, OutputMode, Track};
use auris_player::PlayerEngine;
use auris_player::ffmpeg::{ffmpeg_path, ffprobe_path};
use auris_sources::SourcesManager;

const PIECES: usize = 4;

/// Pieces of 2 s of a tone. `None` when this ffmpeg has no such encoder.
fn pieces(dir: &Path, ext: &str, codec: &str, format: &str) -> Option<()> {
    let made = std::process::Command::new(ffmpeg_path()?)
        .args(["-v", "error", "-y", "-f", "lavfi", "-i"])
        .arg("sine=frequency=440:duration=8:sample_rate=44100")
        .args(["-ac", "2", "-c:a", codec, "-f", "segment"])
        .args(["-segment_time", "2", "-segment_format", format])
        .arg(dir.join(format!("%d.{ext}")))
        .status();
    made.is_ok_and(|s| s.success()).then_some(())
}

fn answer(mut client: TcpStream, dir: &Path, ext: &str) {
    let mut request = [0u8; 4096];
    let n = client.read(&mut request).unwrap_or(0);
    let request = String::from_utf8_lossy(&request[..n]);
    let name = request.split([' ', '/']).nth(2).unwrap_or("");
    let body = if name == "live.m3u8" {
        // no #EXT-X-ENDLIST: more pieces are to come
        let list: String = (0..PIECES)
            .map(|i| format!("#EXTINF:2.0,\n{i}.{ext}\n"))
            .collect();
        format!(
            "#EXTM3U\n#EXT-X-VERSION:3\n#EXT-X-TARGETDURATION:3\n#EXT-X-MEDIA-SEQUENCE:0\n{list}"
        )
        .into_bytes()
    } else {
        std::fs::read(dir.join(name)).unwrap_or_default()
    };
    let status = if body.is_empty() {
        "404 Not Found"
    } else {
        "200 OK"
    };
    let head = format!(
        "HTTP/1.1 {status}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
        body.len()
    );
    let _ = client.write_all(head.as_bytes());
    let _ = client.write_all(&body);
}

/// Address of a radio that serves the pieces of `dir`.
fn radio(dir: PathBuf, ext: &'static str) -> String {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let url = format!("http://{}/live.m3u8", listener.local_addr().unwrap());
    std::thread::spawn(move || {
        for client in listener.incoming().flatten() {
            let dir = dir.clone();
            std::thread::spawn(move || answer(client, &dir, ext));
        }
    });
    url
}

fn player() -> Arc<PlayerEngine> {
    let sources = Arc::new(SourcesManager::new(vec![]).unwrap());
    let engine = PlayerEngine::start(sources, None, 100, false);
    engine.set_output_mode(OutputMode::Browser);
    engine
}

/// Seconds of sound heard with "Play here" within 15 s, up to 1.
fn listen(engine: &PlayerEngine, url: &str) -> f64 {
    let mut heard = engine.browser_tx.subscribe();
    engine.play_queue(vec![Track::new(url.into(), "radio".into())], 0);
    let deadline = Instant::now() + Duration::from_secs(15);
    let (mut samples, mut rate) = (0usize, 44_100);
    while Instant::now() < deadline && samples < rate * 2 {
        match heard.try_recv() {
            Ok(BrowserFrame::Spec { rate: r, .. }) => rate = r as usize,
            Ok(BrowserFrame::Pcm(pcm)) => samples += pcm.iter().filter(|s| s.abs() > 0.01).count(),
            Ok(_) => {}
            Err(_) => std::thread::sleep(Duration::from_millis(10)),
        }
    }
    samples as f64 / 2.0 / rate as f64
}

#[test]
fn an_hls_radio_plays_1145() {
    if ffmpeg_path().is_none() || ffprobe_path().is_none() {
        eprintln!("no ffmpeg: skipped");
        return;
    }
    let kinds = [
        ("aac", "aac", "adts"),
        ("ts", "aac", "mpegts"),
        ("mp3", "libmp3lame", "mp3"),
    ];
    std::thread::scope(|s| {
        for (ext, codec, format) in kinds {
            s.spawn(move || {
                let name = format!("auris-hls-1145-{ext}-{}", std::process::id());
                let dir = std::env::temp_dir().join(name);
                std::fs::create_dir_all(&dir).unwrap();
                if pieces(&dir, ext, codec, format).is_none() {
                    eprintln!("no {codec}: {ext} skipped");
                    return;
                }
                let engine = player();
                let secs = listen(&engine, &radio(dir.clone(), ext));
                let st = engine.state();
                engine.stop();
                let _ = std::fs::remove_dir_all(dir);
                assert!(secs >= 0.8, "{ext}: {secs:.2} s of sound");
                assert!(st.is_live, "{ext}: shown as a file");
            });
        }
    });
}
