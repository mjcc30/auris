//! #1061: the engine tells the "Play here" page to silence the sound it still
//! holds when a command cuts the sound, never when a track ends by itself.

use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicU32, Ordering};
use std::time::{Duration, Instant};

use auris_core::{
    BrowserFrame, OutputMode, PlayStatus, PlaybackSettings, RepeatMode, Source, Track,
};
use auris_player::PlayerEngine;
use auris_sources::SourcesManager;
use tokio::sync::broadcast::{Receiver, error::TryRecvError};

/// Mono 16-bit WAV of a constant level, so that each track is recognised.
fn write_wav(path: &Path, rate: u32, secs: f64, level: i16) {
    let data: Vec<u8> = std::iter::repeat_n(level.to_le_bytes(), (rate as f64 * secs) as usize)
        .flatten()
        .collect();
    let mut v = Vec::new();
    v.extend_from_slice(b"RIFF");
    v.extend_from_slice(&(36 + data.len() as u32).to_le_bytes());
    v.extend_from_slice(b"WAVEfmt ");
    v.extend_from_slice(&16u32.to_le_bytes());
    v.extend_from_slice(&1u16.to_le_bytes()); // PCM
    v.extend_from_slice(&1u16.to_le_bytes());
    v.extend_from_slice(&rate.to_le_bytes());
    v.extend_from_slice(&(rate * 2).to_le_bytes());
    v.extend_from_slice(&2u16.to_le_bytes());
    v.extend_from_slice(&16u16.to_le_bytes());
    v.extend_from_slice(b"data");
    v.extend_from_slice(&(data.len() as u32).to_le_bytes());
    v.extend_from_slice(&data);
    std::fs::write(path, v).unwrap();
}

const LOW: i16 = 8_000;
const HIGH: i16 = 24_000;

struct Player {
    engine: Arc<PlayerEngine>,
    rx: Receiver<BrowserFrame>,
    dir: PathBuf,
    tracks: Vec<Track>,
    flushes: usize,
    specs: usize,
    /// Level of the last sound received.
    level: i16,
}

impl Player {
    /// "Play here" engine with one track per `(rate, seconds, level)`.
    fn new(files: &[(u32, f64, i16)]) -> Self {
        static SEQ: AtomicU32 = AtomicU32::new(0);
        let n = SEQ.fetch_add(1, Ordering::Relaxed);
        let dir = std::env::temp_dir().join(format!("auris-1061-{}-{n}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let source = Source::new_local("local", dir.to_str().unwrap());
        let tracks = files
            .iter()
            .enumerate()
            .map(|(i, &(rate, secs, level))| {
                write_wav(&dir.join(format!("{i}.wav")), rate, secs, level);
                Track::new(format!("src://{}/{i}.wav", source.id), format!("t{i}"))
            })
            .collect();
        let sources = Arc::new(SourcesManager::new(vec![source]).unwrap());
        let engine = PlayerEngine::start(sources, None, 100, false);
        engine.set_output_mode(OutputMode::Browser);
        let rx = engine.browser_tx.subscribe();
        Self {
            engine,
            rx,
            dir,
            tracks,
            flushes: 0,
            specs: 0,
            level: 0,
        }
    }

    fn playback(&self, gapless: bool, crossfade_secs: f64) {
        self.engine.apply_playback(&PlaybackSettings {
            gapless,
            crossfade_secs,
            ..Default::default()
        });
    }

    /// Reads the frames already sent.
    fn read(&mut self) {
        loop {
            match self.rx.try_recv() {
                Ok(BrowserFrame::Flush) => self.flushes += 1,
                Ok(BrowserFrame::Spec { .. }) => self.specs += 1,
                Ok(BrowserFrame::Pcm(s)) => {
                    if let Some(x) = s.last() {
                        self.level = (x * f32::from(i16::MAX)).round() as i16;
                    }
                }
                Err(TryRecvError::Lagged(n)) => panic!("{n} frames lost by the test"),
                Err(_) => return,
            }
        }
    }

    fn wait(&mut self, what: &str, done: impl Fn(&Self) -> bool) {
        let deadline = Instant::now() + Duration::from_secs(15);
        loop {
            self.read();
            if done(self) {
                return;
            }
            assert!(Instant::now() < deadline, "{what}");
            std::thread::sleep(Duration::from_millis(5));
        }
    }

    /// Reads for `secs` more: a frame sent late is not missed.
    fn listen(&mut self, secs: f64) {
        let end = Instant::now() + Duration::from_secs_f64(secs);
        while Instant::now() < end {
            self.read();
            std::thread::sleep(Duration::from_millis(5));
        }
    }

    /// Starts the first track and forgets what this start sent.
    fn play(&mut self) {
        self.level = 0;
        self.engine.play_queue(self.tracks.clone(), 0);
        self.wait("no sound", |p| p.level != 0);
        self.flushes = 0;
        self.specs = 0;
    }
}

impl Drop for Player {
    fn drop(&mut self) {
        self.engine.stop();
        let _ = std::fs::remove_dir_all(&self.dir);
    }
}

#[test]
fn a_command_that_cuts_the_sound_flushes_once_1061() {
    type Act = fn(&PlayerEngine, &[Track]);
    let actions: [(&str, Act); 9] = [
        ("stop", |e, _| e.stop()),
        ("pause", |e, _| e.pause()),
        ("next", |e, _| e.next()),
        ("previous", |e, _| e.prev()),
        ("seek", |e, _| e.seek(6.0)),
        ("another track", |e, t| e.play_uri(t[1].uri.clone())),
        ("another list", |e, t| e.play_queue(t.to_vec(), 1)),
        ("a track of the queue", |e, _| e.play_queue_index(1)),
        ("clear the queue", |e, _| e.clear_queue()),
    ];
    for (name, act) in actions {
        let mut p = Player::new(&[(44_100, 20.0, LOW), (44_100, 20.0, HIGH)]);
        p.play();
        act(&p.engine, &p.tracks.clone());
        p.wait(name, |p| p.flushes > 0);
        p.listen(0.5);
        assert_eq!(p.flushes, 1, "{name}");
    }
}

#[test]
fn no_old_sound_follows_the_flush_1061() {
    let mut p = Player::new(&[(44_100, 20.0, LOW), (44_100, 20.0, HIGH)]);
    p.play();
    p.engine.next();
    p.wait("next", |p| p.flushes > 0);
    p.level = 0;
    p.wait("the next track gives no sound", |p| p.level != 0);
    // one piece of the old track may be on its way when the flush leaves
    p.listen(0.3);
    assert!((p.level - HIGH).abs() < 10, "old sound: {}", p.level);
}

#[test]
fn a_command_that_leaves_the_sound_alone_does_not_flush_1061() {
    let mut p = Player::new(&[(44_100, 20.0, LOW), (44_100, 20.0, HIGH)]);
    p.play();
    p.engine.set_volume(40);
    p.engine.set_repeat(RepeatMode::One);
    p.engine.play_queue_index(99); // no such track: the current one goes on
    p.engine.remove_queue_item(1);
    p.engine.resume();
    p.listen(0.6);
    assert_eq!(p.engine.state().status, PlayStatus::Playing);
    assert_eq!(p.flushes, 0);
}

#[test]
fn the_end_of_the_queue_does_not_flush_1061() {
    let mut p = Player::new(&[(44_100, 1.0, LOW)]);
    p.play();
    p.wait("the queue never ended", |p| {
        p.engine.state().status == PlayStatus::Stopped
    });
    p.listen(0.3);
    assert_eq!(p.flushes, 0);
}

#[test]
fn a_track_repeated_alone_does_not_flush_1061() {
    let mut p = Player::new(&[(44_100, 1.0, LOW)]);
    p.engine.set_repeat(RepeatMode::One);
    p.playback(false, 0.0);
    p.play();
    p.wait("the track was not repeated twice", |p| p.specs >= 2);
    assert_eq!(p.flushes, 0);
}

/// The case missed by two versions of the page: the queue comes back to its only
/// track about 3 s before its end is heard, and nothing marks it in the sound.
#[test]
fn repeat_all_on_one_track_without_a_gap_does_not_flush_1061() {
    let mut p = Player::new(&[(44_100, 2.0, LOW)]);
    p.engine.set_repeat(RepeatMode::All);
    p.playback(true, 0.0);
    p.play();
    p.listen(5.0);
    assert_eq!(p.engine.state().status, PlayStatus::Playing);
    assert_eq!(p.specs, 0, "the loops were not gapless");
    assert_eq!(p.flushes, 0);
}

#[test]
fn the_next_track_by_itself_does_not_flush_1061() {
    // (rate of the next track, gapless, crossfade)
    for (rate, gapless, crossfade) in [
        (96_000, true, 0.0),
        (44_100, false, 0.0),
        (44_100, true, 0.0),
        (44_100, true, 1.0),
    ] {
        let case = format!("{rate} Hz, gapless {gapless}, crossfade {crossfade} s");
        let mut p = Player::new(&[(44_100, 2.0, LOW), (rate, 2.0, HIGH)]);
        p.playback(gapless, crossfade);
        p.play();
        p.wait(&case, |p| (p.level - HIGH).abs() < 10);
        assert_eq!(p.flushes, 0, "{case}");
    }
}
