//! Crossfades as a listener of "Play here" hears them. The tracks with an even
//! place in the list sound on the left, the others on the right: the level of
//! each one is known at every frame, also while they are mixed.

use std::f64::consts::FRAC_PI_2;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicU32, Ordering};
use std::time::{Duration, Instant};

use auris_core::{BrowserFrame, OutputMode, PlaybackSettings, RepeatMode, Source, Track};
use auris_player::PlayerEngine;
use auris_sources::SourcesManager;
use tokio::sync::broadcast::{Receiver, error::TryRecvError};

const LEVEL: i16 = 16_384; // 0.5
/// A fade starts on a packet: 1152 frames in a WAV file.
const PACKET: usize = 1152;

/// 16-bit stereo WAV, a constant level on one side only.
fn write_wav(path: &Path, rate: u32, right: bool, secs: f64) {
    let frames = (f64::from(rate) * secs) as u32;
    let data_len = frames * 4;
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
    let frame = if right { [0, LEVEL] } else { [LEVEL, 0] };
    let bytes = [frame[0].to_le_bytes(), frame[1].to_le_bytes()].concat();
    v.extend(bytes.repeat(frames as usize));
    std::fs::write(path, v).unwrap();
}

struct Player {
    engine: Arc<PlayerEngine>,
    rx: Receiver<BrowserFrame>,
    dir: PathBuf,
    /// Levels heard on the left and on the right, 1.0 = the one of the files.
    heard: Vec<[f32; 2]>,
}

impl Player {
    /// Plays tracks of these lengths.
    fn play(rate: u32, secs: &[f64], settings: &PlaybackSettings) -> Self {
        static SEQ: AtomicU32 = AtomicU32::new(0);
        let n = SEQ.fetch_add(1, Ordering::Relaxed);
        let dir = std::env::temp_dir().join(format!("auris-1081-{}-{n}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let source = Source::new_local("local", dir.to_str().unwrap());
        let tracks = secs.iter().enumerate().map(|(i, &s)| {
            write_wav(&dir.join(format!("{i}.wav")), rate, i % 2 == 1, s);
            Track::new(format!("src://{}/{i}.wav", source.id), format!("t{i}"))
        });
        let tracks = tracks.collect();
        let sources = Arc::new(SourcesManager::new(vec![source]).unwrap());
        let engine = PlayerEngine::start(sources, None, 100, false);
        engine.set_output_mode(OutputMode::Browser);
        engine.apply_playback(settings);
        let rx = engine.browser_tx.subscribe();
        engine.play_queue(tracks, 0);
        Self {
            engine,
            rx,
            dir,
            heard: Vec::new(),
        }
    }

    fn read(&mut self) {
        loop {
            match self.rx.try_recv() {
                Ok(BrowserFrame::Pcm(s)) => {
                    let frames = s.as_chunks::<2>().0.iter();
                    self.heard.extend(frames.map(|f| f.map(|x| x * 2.0)));
                }
                Ok(_) => {}
                Err(TryRecvError::Lagged(n)) => panic!("{n} pieces lost by the test"),
                Err(_) => return,
            }
        }
    }

    /// Reads until `done`.
    fn wait(&mut self, what: &str, done: impl Fn(&Self) -> bool) {
        let deadline = Instant::now() + Duration::from_secs(40);
        while !done(self) {
            assert!(Instant::now() < deadline, "{what}: {}", self.heard.len());
            std::thread::sleep(Duration::from_millis(5));
            self.read();
        }
    }
}

impl Drop for Player {
    fn drop(&mut self) {
        self.engine.stop();
        let _ = std::fs::remove_dir_all(&self.dir);
    }
}

fn crossfade(secs: f64) -> PlaybackSettings {
    PlaybackSettings {
        crossfade_secs: secs,
        ..Default::default()
    }
}

/// Runs the cases side by side: each one lasts as long as its music.
fn at_once<T: Send>(cases: impl IntoIterator<Item = T>, run: impl Fn(T) + Sync) {
    std::thread::scope(|s| {
        for case in cases {
            s.spawn(|| run(case));
        }
    });
}

/// The decoder of the first track was stopped as soon as the next one opened:
/// only what its ring held was mixed, 2.5 s at 44.1 kHz and 0.6 s at 192 kHz.
#[test]
fn both_tracks_are_heard_until_the_end_of_the_fade_1081() {
    let cases = [(44_100, 3.0), (44_100, 8.0), (192_000, 5.0)];
    at_once(cases, |(rate, fade)| {
        let frames = |secs: f64| (secs * f64::from(rate)) as usize;
        // a fade takes at most half of a track (#1141)
        let (first, next) = (2.0 * fade + 1.0, 2.0 * fade);
        let mut p = Player::play(rate, &[first, next], &crossfade(fade));
        let (start, end) = (frames(first - fade), frames(first));
        p.wait("the fade", |p| p.heard.len() > end + PACKET);
        for (i, &[first, next]) in p.heard.iter().enumerate() {
            let at = |i: usize| {
                let done = i.saturating_sub(start) as f64 / frames(fade) as f64;
                let angle = done.min(1.0) * FRAC_PI_2;
                (angle.cos() as f32, angle.sin() as f32)
            };
            // the fade starts at most one packet late
            let (now, late) = (at(i), at(i.saturating_sub(PACKET)));
            let case = format!("{rate} Hz, {fade} s, frame {i} of {start}..{end}");
            assert!(
                (now.0 - 0.001..=late.0 + 0.001).contains(&first),
                "{case}: first track at {first}, not {}",
                now.0
            );
            assert!(
                (late.1 - 0.001..=now.1 + 0.001).contains(&next),
                "{case}: next track at {next}, not {}",
                now.1
            );
        }
    });
}

/// Title, position and history change with the sound, not when the next track
/// opens.
#[test]
fn the_title_changes_when_the_fade_is_heard_1078() {
    let automix = PlaybackSettings {
        automix: true,
        automix_max_secs: 2,
        ..Default::default()
    };
    at_once([crossfade(3.0), automix], |settings| {
        let secs = [6.0, 7.0, 6.0];
        let mut p = Player::play(44_100, &secs, &settings);
        p.wait("no sound", |p| !p.heard.is_empty());
        let mut shown = Some(0);
        let mut titles = Vec::new();
        while shown.is_some() {
            // the state is read first: what it says was already sent
            let st = p.engine.state();
            std::thread::sleep(Duration::from_millis(20));
            p.read();
            assert!(
                st.position_secs <= st.duration_secs + 0.05,
                "{} s in a track of {} s",
                st.position_secs,
                st.duration_secs
            );
            if st.queue_index != shown {
                titles.push(p.heard.len() as f64 / 44_100.0);
                shown = st.queue_index;
            }
        }
        // the first frame where a side that was silent sounds
        let starts = p.heard.windows(2).enumerate().filter_map(|(i, w)| {
            let starts = (0..2).any(|side| w[0][side] == 0.0 && w[1][side] != 0.0);
            starts.then_some((i + 1) as f64 / 44_100.0)
        });
        let starts: Vec<f64> = starts.collect();
        assert_eq!(starts.len(), 2, "{starts:?}, titles at {titles:?}");
        for (title, start) in titles.iter().zip(&starts) {
            let late = title - start;
            assert!(
                (0.0..0.5).contains(&late),
                "{titles:?}, fades at {starts:?}"
            );
        }
    });
}

/// The next track opens late: the fade is shorter, and still ends with the first
/// track instead of being cut in the middle.
#[test]
fn a_late_fade_ends_with_the_first_track_1078() {
    // a fade as long as the track: it is under way before the next one opens
    let mut p = Player::play(44_100, &[5.0, 6.0], &crossfade(5.0));
    let end = 5 * 44_100;
    p.wait("the fade", |p| p.heard.len() > end + PACKET);
    let steps = p.heard.windows(2).map(|w| (w[1][1] - w[0][1]).abs());
    let (at, step) = steps
        .enumerate()
        .max_by(|a, b| a.1.total_cmp(&b.1))
        .unwrap();
    assert!(step < 0.001, "the next track jumps by {step} at frame {at}");
    assert!(p.heard[end][1] > 0.999 && p.heard[end][0] < 0.001);
}

/// "Repeat one" with a fade went on to the next track of the list.
#[test]
fn a_track_repeated_alone_loops_without_a_fade_1082() {
    let automix = PlaybackSettings {
        automix: true,
        automix_max_secs: 2,
        ..Default::default()
    };
    // asked at the start, then once the next track waits for its turn
    let cases = [
        (crossfade(2.0), 0.0),
        (automix.clone(), 0.0),
        (crossfade(2.0), 1.0),
        (automix, 1.0),
    ];
    at_once(cases, |(settings, asked)| {
        let mut p = Player::play(44_100, &[4.0, 4.0], &settings);
        p.wait("no sound", |p| p.heard.len() as f64 >= asked * 44_100.0);
        p.engine.set_repeat(RepeatMode::One);
        p.wait("three turns", |p| p.heard.len() > 12 * 44_100);
        let at = p.heard.iter().position(|&[l, r]| l < 0.999 || r != 0.0);
        assert_eq!(at, None, "not the first track alone, at full level");
        assert_eq!(p.engine.state().queue_index, Some(0));
    });
}
