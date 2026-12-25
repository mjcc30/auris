//! #1072: after a pause or a slow source, the "Play here" stream goes on in
//! real time instead of sending all the missed time at once.
//!
//! The sound sent is compared with the time really elapsed, read after it: a
//! busy machine can only send less, never more.

use std::sync::atomic::{AtomicBool, AtomicU8, AtomicU64, Ordering};
use std::sync::{Arc, RwLock};
use std::time::{Duration, Instant};

use auris_core::BrowserFrame;
use ringbuf::traits::Producer;
use tokio::sync::broadcast;

use super::super::{AudioOutput, Prod, make_ring};
use super::{MAX_CATCH_UP, SendClock};
use crate::decoder::{Chunk, ChunkData, OutputSpec};
use crate::eq::EqConfig;
use crate::karaoke::KaraokeCfg;

const RATE: u32 = 44_100;
/// 0.1 s of sound per chunk.
const CHUNK: usize = RATE as usize / 10;
/// Time without sound sent: far above `AHEAD`.
const GAP: Duration = Duration::from_millis(1500);
/// Sound the stream may be ahead of the clock: the chunk being played, plus
/// the short lateness it catches up.
const AHEAD: f64 = 0.1 + 0.25;

struct Listener {
    out: AudioOutput,
    prod: Prod,
    generation: Arc<AtomicU64>,
    frames_out: Arc<AtomicU64>,
    rx: broadcast::Receiver<BrowserFrame>,
    received: usize,
}

impl Listener {
    fn new() -> Self {
        let mut out = AudioOutput::browser_only("Browser");
        let (prod, cons) = make_ring(64);
        let (browser_tx, rx) = broadcast::channel(128);
        let generation = Arc::new(AtomicU64::new(1));
        let frames_out = Arc::new(AtomicU64::new(0));
        let spec = OutputSpec {
            rate: RATE,
            channels: 2,
            bits: 16,
            is_dsd_dop: false,
        };
        out.build_stream(
            &spec,
            cons,
            Arc::new(AtomicU8::new(100)),
            Arc::new(AtomicBool::new(false)),
            frames_out.clone(),
            generation.clone(),
            Arc::new(AtomicU8::new(100)),
            Arc::new(AtomicU8::new(0)),
            Arc::new(AtomicU8::new(0)),
            Arc::new(AtomicU8::new(1)),
            browser_tx,
            Arc::new(RwLock::new(EqConfig::default())),
            Arc::new(RwLock::new(KaraokeCfg::default())),
        )
        .unwrap();
        Self {
            out,
            prod,
            generation,
            frames_out,
            rx,
            received: 0,
        }
    }

    fn push(&mut self, chunks: usize) {
        let generation = self.generation.load(Ordering::Relaxed);
        for _ in 0..chunks {
            let chunk = Chunk {
                generation,
                data: ChunkData::F32(vec![0.5; CHUNK * 2]),
            };
            assert!(self.prod.try_push(chunk).is_ok(), "ring full");
        }
    }

    /// Seconds of sound received by the browser so far.
    fn heard(&mut self) -> f64 {
        while let Ok(BrowserFrame::Pcm(samples)) = self.rx.try_recv() {
            self.received += samples.len() / 2;
        }
        self.received as f64 / f64::from(RATE)
    }

    /// Position shown, in seconds.
    fn position(&self) -> f64 {
        self.frames_out.load(Ordering::Relaxed) as f64 / f64::from(RATE)
    }

    fn wait_heard(&mut self, secs: f64) {
        let limit = Instant::now() + Duration::from_secs(30);
        while self.heard() < secs {
            assert!(Instant::now() < limit, "the music does not go on");
            std::thread::sleep(Duration::from_millis(5));
        }
    }

    /// From `since`, the sound and the position go on in real time.
    fn assert_real_time(&mut self, since: Instant, heard: f64, position: f64) {
        self.wait_heard(heard + 0.5);
        let sound = self.heard() - heard;
        let moved = self.position() - position;
        let elapsed = since.elapsed().as_secs_f64();
        assert!(
            sound <= elapsed + AHEAD,
            "{sound:.2} s of sound sent in {elapsed:.2} s"
        );
        assert!(
            moved <= elapsed + AHEAD,
            "position moved by {moved:.2} s in {elapsed:.2} s"
        );
    }
}

/// Ten minutes of the real chunk size, on a simulated clock: each wait ends a
/// little late, and one chunk in 100 comes after a short stall.
#[test]
fn a_track_without_a_stop_does_not_drift_1072() {
    const FRAMES: u64 = 8192;
    let start = Instant::now();
    let mut clock = SendClock::new(RATE, start);
    let mut now = start;
    let mut frames = 0;
    for i in 1..=(600 * u64::from(RATE) / FRAMES) {
        if i % 100 == 0 {
            now += MAX_CATCH_UP - Duration::from_millis(20);
        }
        let wait = clock.sent(FRAMES, now);
        frames += FRAMES;
        if !wait.is_zero() {
            now += wait + Duration::from_millis(i % 16);
        }
    }
    let sound = frames as f64 / f64::from(RATE);
    let real = (now - start).as_secs_f64();
    assert!(
        (sound - real).abs() < 0.02,
        "{sound:.3} s of sound in {real:.3} s"
    );
}

#[test]
fn only_a_short_lateness_is_caught_up_1072() {
    let start = Instant::now();
    let second = Duration::from_secs(1);
    let mut clock = SendClock::new(RATE, start);
    assert_eq!(clock.sent(RATE.into(), start), second);

    let short = start + second + MAX_CATCH_UP;
    assert_eq!(clock.sent(RATE.into(), short), second - MAX_CATCH_UP);

    let long = start + 2 * second + MAX_CATCH_UP + Duration::from_millis(1);
    assert_eq!(clock.sent(RATE.into(), long), second);
}

#[test]
fn a_pause_does_not_skip_the_music_1072() {
    let mut l = Listener::new();
    l.push(60);
    l.wait_heard(0.2);
    l.out.pause();
    std::thread::sleep(GAP);
    let (heard, position) = (l.heard(), l.position());
    let since = Instant::now();
    l.out.resume();
    l.assert_real_time(since, heard, position);
}

#[test]
fn a_slow_source_is_not_caught_up_at_once_1072() {
    let mut l = Listener::new();
    l.push(2);
    l.wait_heard(0.2);
    std::thread::sleep(GAP);
    let (heard, position) = (l.heard(), l.position());
    let since = Instant::now();
    l.push(60);
    l.assert_real_time(since, heard, position);
}

#[test]
fn a_seek_during_a_pause_starts_at_the_new_position_1072() {
    let mut l = Listener::new();
    l.push(30);
    l.wait_heard(0.2);
    l.out.pause();
    std::thread::sleep(GAP);
    // as the engine does: the chunks already in the ring become stale
    l.generation.fetch_add(1, Ordering::Relaxed);
    l.frames_out.store(90 * u64::from(RATE), Ordering::Relaxed);
    l.push(30);
    let heard = l.heard();
    let since = Instant::now();
    l.out.resume();
    l.assert_real_time(since, heard, 90.0);
}
