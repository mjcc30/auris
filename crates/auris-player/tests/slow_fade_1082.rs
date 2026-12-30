//! #1082: a crossfade or automix towards a track that comes slowly over HTTP, or
//! breaks: no long silence, and nothing stuck. What is heard is what "Play here"
//! receives: the tracks with an even place in the list have a low level, the
//! others a high one.

use std::io::{Read, Write};
use std::net::TcpListener;
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::{Duration, Instant};

use auris_core::{BrowserFrame, OutputMode, PlayStatus, PlaybackSettings, Track};
use auris_player::PlayerEngine;
use auris_sources::SourcesManager;
use tokio::sync::broadcast::{Receiver, error::TryRecvError};

/// `HttpFile` reads the file by pieces of 1 MB: 6 s of sound at 44.1 kHz.
const PIECE: usize = 1024 * 1024;

/// Stereo WAV of a constant level.
fn wav(rate: u32, level: i16, secs: u32) -> Vec<u8> {
    let data_len = secs * rate * 4;
    let mut v = b"RIFF".to_vec();
    v.extend_from_slice(&(36 + data_len).to_le_bytes());
    v.extend_from_slice(b"WAVEfmt ");
    v.extend_from_slice(&16u32.to_le_bytes());
    v.extend_from_slice(&1u16.to_le_bytes()); // PCM
    v.extend_from_slice(&2u16.to_le_bytes());
    v.extend_from_slice(&rate.to_le_bytes());
    v.extend_from_slice(&(rate * 4).to_le_bytes());
    v.extend_from_slice(&4u16.to_le_bytes());
    v.extend_from_slice(&16u16.to_le_bytes());
    v.extend_from_slice(b"data");
    v.extend_from_slice(&data_len.to_le_bytes());
    v.extend(level.to_le_bytes().repeat((secs * rate * 2) as usize));
    v
}

/// How the server answers a request for the bytes from this one on: after how
/// long, `None` = refused.
type Answer = Box<dyn Fn(usize) -> Option<Duration> + Send + Sync>;

struct Served {
    file: Vec<u8>,
    answer: Answer,
    requests: AtomicUsize,
}

/// Serves `/<place>.wav` by ranges, each request on its own thread.
fn serve(files: &Arc<Vec<Served>>) -> String {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let host = listener.local_addr().unwrap().to_string();
    let files = files.clone();
    std::thread::spawn(move || {
        for mut sock in listener.incoming().flatten() {
            let files = files.clone();
            std::thread::spawn(move || {
                let mut buf = [0u8; 8192];
                let n = sock.read(&mut buf).unwrap_or(0);
                let request = String::from_utf8_lossy(&buf[..n]).to_ascii_lowercase();
                let place = request
                    .split_once(" /")
                    .and_then(|(_, r)| r.split_once('.'));
                let Some(served) = place.and_then(|(p, _)| files.get(p.parse::<usize>().ok()?))
                else {
                    return;
                };
                served.requests.fetch_add(1, Ordering::SeqCst);
                let range = request.split_once("range: bytes=").map_or("", |(_, r)| r);
                let (from, to) = range
                    .lines()
                    .next()
                    .and_then(|r| r.split_once('-'))
                    .unwrap_or(("", ""));
                let last = served.file.len() - 1;
                let from = from.parse().unwrap_or(0).min(last);
                let to = to.trim().parse().unwrap_or(last).clamp(from, last);
                let Some(wait) = (served.answer)(from) else {
                    let _ = write!(
                        sock,
                        "HTTP/1.1 404 Not Found\r\nContent-Length: 0\r\nConnection: close\r\n\r\n"
                    );
                    return;
                };
                std::thread::sleep(wait);
                let _ = write!(
                    sock,
                    "HTTP/1.1 206 Partial Content\r\nContent-Range: bytes {from}-{to}/{}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                    served.file.len(),
                    to - from + 1
                );
                let _ = sock.write_all(&served.file[from..=to]);
            });
        }
    });
    host
}

fn at_once_answered(_: usize) -> Option<Duration> {
    Some(Duration::ZERO)
}

struct Player {
    engine: Arc<PlayerEngine>,
    rx: Receiver<BrowserFrame>,
    files: Arc<Vec<Served>>,
    /// When sound was last received, and the place of its track (0 or 1).
    last: Option<(Instant, usize)>,
    /// Frames of sound received so far.
    sound: usize,
}

impl Player {
    fn play(rate: u32, settings: &PlaybackSettings, tracks: Vec<(u32, Answer)>) -> Self {
        let files: Vec<_> = tracks
            .into_iter()
            .enumerate()
            .map(|(i, (secs, answer))| Served {
                file: wav(rate, if i % 2 == 0 { 6_000 } else { 24_000 }, secs),
                answer,
                requests: AtomicUsize::new(0),
            })
            .collect();
        let files = Arc::new(files);
        let host = serve(&files);
        let queue = (0..files.len())
            .map(|i| Track::new(format!("http://{host}/{i}.wav"), i.to_string()))
            .collect();
        let sources = Arc::new(SourcesManager::new(vec![]).unwrap());
        let engine = PlayerEngine::start(sources, None, 100, false);
        engine.set_output_mode(OutputMode::Browser);
        engine.apply_playback(settings);
        let rx = engine.browser_tx.subscribe();
        engine.play_queue(queue, 0);
        Self {
            engine,
            rx,
            files,
            last: None,
            sound: 0,
        }
    }

    /// Reads until `done`. Longest time without sound from the first one on.
    fn silence_until(&mut self, what: &str, done: impl Fn(&Self) -> bool) -> Duration {
        let deadline = Instant::now() + Duration::from_secs(40);
        let mut longest = Duration::ZERO;
        while !done(self) {
            assert!(
                Instant::now() < deadline,
                "{what}: {:?}",
                self.engine.state()
            );
            match self.rx.try_recv() {
                Ok(BrowserFrame::Pcm(s)) => {
                    let level = s.iter().fold(0f32, |m, x| m.max(x.abs()));
                    if level > 0.01 {
                        let gap = self.last.map_or(Duration::ZERO, |(at, _)| at.elapsed());
                        longest = longest.max(gap);
                        self.sound += s.len() / 2;
                        self.last = Some((Instant::now(), usize::from(level > 0.6)));
                    }
                }
                Err(TryRecvError::Lagged(n)) => panic!("{n} pieces lost by the test"),
                _ => std::thread::sleep(Duration::from_millis(2)),
            }
        }
        longest
    }

    fn hears(&self, track: usize) -> bool {
        self.last.is_some_and(|(_, t)| t == track)
    }

    fn requests(&self, track: usize) -> usize {
        self.files[track].requests.load(Ordering::SeqCst)
    }
}

impl Drop for Player {
    fn drop(&mut self) {
        self.engine.stop();
    }
}

fn automix() -> PlaybackSettings {
    PlaybackSettings {
        automix: true,
        automix_max_secs: 2,
        ..Default::default()
    }
}

fn crossfade(secs: f64) -> PlaybackSettings {
    PlaybackSettings {
        crossfade_secs: secs,
        ..Default::default()
    }
}

/// The fade starts before the 20 s of the analysis are there. The tempo sent
/// then was thrown away, and the decoder waited for it 5 s more.
#[test]
fn automix_does_not_wait_for_the_analysis_of_a_slow_track_1082() {
    let slow = |_| Some(Duration::from_millis(500));
    let mut p = Player::play(
        44_100,
        &automix(),
        vec![(6, Box::new(at_once_answered)), (40, Box::new(slow))],
    );
    let silence = p.silence_until("the next track never started", |p| p.hears(1));
    assert!(silence < Duration::from_secs(1), "{silence:?} at the fade");
    // a jump in it, its analysis is not over yet
    p.silence_until("the title", |p| p.engine.state().queue_index == Some(1));
    p.engine.seek(20.0);
    p.last = None;
    let asked = Instant::now();
    p.silence_until("silent after the jump", |p| p.hears(1));
    let silence = asked.elapsed();
    assert!(silence < Duration::from_secs(3), "{silence:?} after a jump");
}

/// The setting changes while the next track opens, then while it is analysed:
/// nobody sent the tempo.
#[test]
fn automix_switched_off_before_the_fade_1082() {
    std::thread::scope(|s| {
        for requests in [1, 3] {
            s.spawn(move || {
                let slow = |_| Some(Duration::from_millis(500));
                let mut p = Player::play(
                    44_100,
                    &automix(),
                    vec![(6, Box::new(at_once_answered)), (40, Box::new(slow))],
                );
                p.silence_until("never opened", |p| p.requests(1) >= requests);
                p.engine.apply_playback(&crossfade(2.0));
                let silence = p.silence_until("the next track never started", |p| p.hears(1));
                assert!(silence < Duration::from_secs(1), "{requests}: {silence:?}");
            });
        }
    });
}

/// The next track breaks after its first piece, before or after the start of the
/// fade. Its failure was lost: the list stayed on it, silent, for good.
#[test]
fn a_next_track_that_breaks_does_not_stop_the_list_1082() {
    let cases = [
        ("automix, early", 44_100, automix(), 0),
        ("automix, late", 44_100, automix(), 500),
        ("crossfade", 192_000, crossfade(2.0), 0),
        ("gapless", 192_000, crossfade(0.0), 0),
    ];
    std::thread::scope(|s| {
        for (name, rate, settings, wait) in cases {
            s.spawn(move || {
                let wait = Duration::from_millis(wait);
                let broken = move |from| (!(PIECE..=5 * PIECE).contains(&from)).then_some(wait);
                let mut p = Player::play(
                    rate,
                    &settings,
                    vec![
                        (6, Box::new(at_once_answered)),
                        (40, Box::new(broken)),
                        (4, Box::new(at_once_answered)),
                    ],
                );
                let before = p.silence_until(name, |p| p.hears(1));
                let started = Instant::now();
                p.silence_until(name, |_| started.elapsed() > Duration::from_millis(500));
                let title = p.engine.state().queue_index;
                assert_eq!(title, Some(1), "{name}: heard under another title");
                p.silence_until(name, |p| p.engine.state().queue_index == Some(2));
                // opened again when it broke before the fade
                assert!(before < Duration::from_secs(3), "{name}: {before:?}");
            });
        }
    });
}

/// The fade starts while the second piece is awaited, which then never comes.
/// The first one, 6 s held for the analysis of automix, was thrown away: silence
/// from the end of the first track to the third one.
#[test]
fn what_automix_held_is_heard_when_the_track_breaks_1150() {
    let broken = |from| {
        if (PIECE..=5 * PIECE).contains(&from) {
            std::thread::sleep(Duration::from_secs(3)); // refused, but late
            return None;
        }
        at_once_answered(from)
    };
    let mut p = Player::play(
        44_100,
        &automix(),
        vec![
            (6, Box::new(at_once_answered)),
            (40, Box::new(broken)),
            (4, Box::new(at_once_answered)),
        ],
    );
    p.silence_until("stuck", |p| {
        p.hears(1) || p.engine.state().queue_index == Some(2)
    });
    assert!(p.hears(1), "nothing heard of the track that breaks");
}

/// Each request takes 1.5 s, and a track needs three before its first sound. A
/// pause meanwhile must not have it downloaded again.
#[test]
fn a_fade_towards_a_slow_server_is_whole_1141() {
    std::thread::scope(|s| {
        for paused in [false, true] {
            s.spawn(move || {
                let slow = |_| Some(Duration::from_millis(1500));
                let mut p = Player::play(
                    44_100,
                    &crossfade(3.0),
                    vec![(14, Box::new(at_once_answered)), (6, Box::new(slow))],
                );
                if paused {
                    p.silence_until("never opened", |p| p.requests(1) == 1);
                    p.engine.pause();
                    std::thread::sleep(Duration::from_secs(6)); // opened meanwhile
                    p.engine.resume();
                }
                p.silence_until("the end", |p| {
                    p.sound > 0 && p.engine.state().status == PlayStatus::Stopped
                });
                let fade = 14.0 + 6.0 - p.sound as f64 / 44_100.0;
                assert!((2.5..3.1).contains(&fade), "paused {paused}: {fade:.2} s");
                assert_eq!(p.requests(1), 4, "paused {paused}: requests");
            });
        }
    });
}

/// The next track opens after the end of the first one. The engine gave it up
/// then, to open it a second time.
#[test]
fn a_crossfade_waits_for_a_track_still_opening_1082() {
    let slow = |_| Some(Duration::from_secs(3));
    let mut p = Player::play(
        44_100,
        &crossfade(2.0),
        vec![(5, Box::new(at_once_answered)), (10, Box::new(slow))],
    );
    let silence = p.silence_until("the next track never started", |p| p.hears(1));
    // 9 s to open, from 5 s before the end
    assert!(silence < Duration::from_secs(6), "{silence:?}");
}
