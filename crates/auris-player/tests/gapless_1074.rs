//! #1074, #1062: with gapless on, every track is heard to its last frame, the
//! next one follows at the next frame, and the state names the track heard.
//! Every frame of the generated files carries its track and its own position.

use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicU32, Ordering};
use std::time::{Duration, Instant};

use auris_core::{BrowserFrame, OutputMode, PlaybackSettings, RepeatMode, Source, Track};
use auris_player::PlayerEngine;
use auris_player::queue_store::SavedQueue;
use auris_sources::SourcesManager;
use tokio::sync::broadcast::{Receiver, error::TryRecvError};

const RATE: u32 = 44_100;

/// 16-bit stereo WAV: the two samples of a frame hold `track << 24 | position`.
/// `announced` = length written in the header, in frames.
fn write_wav(path: &Path, track: u32, frames: u32, announced: u32) {
    let data_len = announced * 4;
    let mut v = Vec::new();
    v.extend_from_slice(b"RIFF");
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
    for i in 0..frames {
        let code = track << 24 | i;
        v.extend_from_slice(&((code >> 16) as u16).to_le_bytes());
        v.extend_from_slice(&(code as u16).to_le_bytes());
    }
    std::fs::write(path, v).unwrap();
}

/// Frames heard in a row: `first..=last` of `track`.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Run {
    track: u32,
    first: u32,
    last: u32,
}

struct Player {
    engine: Arc<PlayerEngine>,
    rx: Receiver<BrowserFrame>,
    dir: PathBuf,
    tracks: Vec<Track>,
    runs: Vec<Run>,
    /// Streams opened on the output: a gapless change opens none.
    specs: usize,
}

impl Player {
    /// "Play here" engine, one track per length in seconds.
    fn new(secs: &[f64]) -> Self {
        let lengths: Vec<_> = secs.iter().map(|&s| (frames(s), frames(s))).collect();
        Self::with_lengths(&lengths)
    }

    /// One track per `(frames, frames announced by the header)`.
    fn with_lengths(lengths: &[(u32, u32)]) -> Self {
        static SEQ: AtomicU32 = AtomicU32::new(0);
        let n = SEQ.fetch_add(1, Ordering::Relaxed);
        let dir = std::env::temp_dir().join(format!("auris-1074-{}-{n}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let source = Source::new_local("local", dir.to_str().unwrap());
        let tracks = (0u32..)
            .zip(lengths)
            .map(|(i, &(real, announced))| {
                write_wav(&dir.join(format!("{i}.wav")), i, real, announced);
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
            runs: Vec::new(),
            specs: 0,
        }
    }

    fn read(&mut self) {
        loop {
            match self.rx.try_recv() {
                Ok(BrowserFrame::Pcm(s)) => {
                    for f in s.as_chunks::<2>().0 {
                        let part = |x: f32| (x * 32_768.0).round() as i16 as u16 as u32;
                        self.heard(part(f[0]) << 16 | part(f[1]));
                    }
                }
                Ok(BrowserFrame::Spec { .. }) => self.specs += 1,
                Ok(BrowserFrame::Flush) => {}
                Err(TryRecvError::Lagged(n)) => panic!("{n} pieces lost by the test"),
                Err(_) => return,
            }
        }
    }

    fn heard(&mut self, code: u32) {
        let (track, at) = (code >> 24, code & 0xFF_FFFF);
        match self.runs.last_mut() {
            Some(r) if r.track == track && r.last + 1 == at => r.last = at,
            _ => self.runs.push(Run {
                track,
                first: at,
                last: at,
            }),
        }
    }

    /// Reads until `done`.
    fn wait(&mut self, what: &str, done: impl Fn(&Self) -> bool) {
        let deadline = Instant::now() + Duration::from_secs(40);
        while !done(self) {
            // a fade makes a run of every mixed frame: only the first ones help
            let runs = &self.runs[..self.runs.len().min(20)];
            assert!(Instant::now() < deadline, "{what}: {runs:?}");
            std::thread::sleep(Duration::from_millis(5));
            self.read();
        }
    }

    /// Starts the list.
    fn play(&mut self) {
        self.engine.play_queue(self.tracks.clone(), 0);
    }

    /// Waits for the frame `at` of `track`. On a loaded machine, the test may see
    /// it late, with the start of what follows.
    fn wait_for(&mut self, track: u32, at: u32) {
        self.wait(&format!("frame {at} of track {track}"), |p| {
            p.runs.iter().any(|r| r.track == track && r.last >= at)
        });
    }

    /// Waits until the whole list was played.
    fn wait_for_the_end(&mut self) {
        self.wait("no sound", |p| !p.runs.is_empty());
        self.wait("the list never ended", |p| p.index().is_none());
        self.read();
    }

    fn index(&self) -> Option<usize> {
        self.engine.state().queue_index
    }
}

impl Drop for Player {
    fn drop(&mut self) {
        self.engine.stop();
        let _ = std::fs::remove_dir_all(&self.dir);
    }
}

fn frames(secs: f64) -> u32 {
    (f64::from(RATE) * secs) as u32
}

/// The whole of `track`.
fn whole(track: u32, secs: f64) -> Run {
    Run {
        track,
        first: 0,
        last: frames(secs) - 1,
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

#[test]
fn every_track_is_heard_to_its_last_frame_1074() {
    // the last list: tracks shorter than what is sent ahead of the listener
    let lists = [
        vec![4.0, 4.0, 4.0],
        vec![6.0, 3.0, 4.5],
        vec![1.5, 1.5, 1.5, 1.5],
    ];
    at_once(lists, |secs| {
        let mut p = Player::new(&secs);
        p.play();
        let last = secs.len() as u32 - 1;
        p.wait_for(last, frames(secs[last as usize]) - 1);
        let want: Vec<_> = (0u32..).zip(&secs).map(|(i, &s)| whole(i, s)).collect();
        assert_eq!(p.runs, want, "{secs:?}");
        assert_eq!(p.specs, 1, "one stream for the whole list");
    });
}

#[test]
fn a_track_shorter_than_announced_leaves_no_hole_1074() {
    let (real, announced) = (frames(4.0), frames(6.0));
    let mut p = Player::with_lengths(&[(real, announced), (real, real)]);
    p.play();
    p.wait_for(1, real - 1);
    assert_eq!(p.runs, [whole(0, 4.0), whole(1, 4.0)]);
    assert_eq!(p.specs, 1);
}

#[test]
fn the_state_names_the_track_heard_1074() {
    let mut p = Player::new(&[4.0, 4.0, 4.0]);
    p.play();
    let deadline = Instant::now() + Duration::from_secs(40);
    let mut seen = Vec::new();
    while p.runs.last() != Some(&whole(2, 4.0)) {
        assert!(Instant::now() < deadline, "{:?}", p.runs);
        // the state is read first: what it says was already sent
        let st = p.engine.state();
        std::thread::sleep(Duration::from_millis(50));
        p.read();
        let Some(heard) = p.runs.last().copied() else {
            continue;
        };
        let Some(shown) = st.queue_index.map(|i| i as u32) else {
            continue; // the list is over
        };
        assert!(shown <= heard.track, "title {shown} shown during {heard:?}");
        if shown == heard.track {
            let sent = f64::from(heard.last + 1) / f64::from(RATE);
            assert!(
                st.position_secs <= sent + 0.05,
                "position {} shown after {sent} s of track {shown}",
                st.position_secs
            );
        }
        if seen.last() != Some(&shown) {
            seen.push(shown);
        }
    }
    assert_eq!(seen, [0, 1, 2]);
}

#[test]
fn repeat_loops_on_the_track_without_a_hole_1074() {
    // the only track of the list, then one track repeated in a longer list
    let cases = [
        (vec![3.0], RepeatMode::All),
        (vec![3.0, 3.0], RepeatMode::One),
    ];
    at_once(cases, |(list, repeat)| {
        let mut p = Player::new(&list);
        p.engine.set_repeat(repeat);
        p.play();
        p.wait("three loops", |p| {
            p.runs.len() >= 3 && p.runs[2].last + 1 == frames(3.0)
        });
        assert_eq!(p.runs[..3], [whole(0, 3.0); 3], "{repeat:?}");
        assert_eq!(p.index(), Some(0));
        assert_eq!(p.specs, 1);
    });
}

#[test]
fn a_pause_while_the_next_track_waits_loses_nothing_1074() {
    let mut p = Player::new(&[4.0, 3.0]);
    p.play();
    p.wait_for(0, frames(3.0));
    p.engine.pause();
    std::thread::sleep(Duration::from_millis(800));
    p.read();
    assert_eq!(p.index(), Some(0));
    p.engine.resume();
    p.wait_for(1, frames(3.0) - 1);
    assert_eq!(p.runs, [whole(0, 4.0), whole(1, 3.0)]);
}

/// Jumps from the frame `from` to `to` seconds in the first of three tracks,
/// then plays the list to its end.
fn jump(from: f64, to: f64) {
    let secs = 6.0;
    let mut p = Player::new(&[secs, secs, secs]);
    p.play();
    p.wait_for(0, frames(from));
    p.engine.seek(to);
    p.wait_for(2, frames(secs) - 1);
    let case = format!("{from} s to {to} s: {:?}", p.runs);
    assert_eq!(p.runs.len(), 4, "{case}");
    assert_eq!((p.runs[0].track, p.runs[0].first), (0, 0), "{case}");
    // a jump lands on a packet: 1152 frames in a WAV file
    let landed = p.runs[1];
    assert_eq!((landed.track, landed.last + 1), (0, frames(secs)), "{case}");
    assert!(landed.first.abs_diff(frames(to)) <= 1152, "{case}");
    assert_eq!(p.runs[2..], [whole(1, secs), whole(2, secs)], "{case}");
}

#[test]
fn a_jump_back_while_the_next_track_waits_stays_in_the_track_1074() {
    // the second one: all was sent ahead, only the listener is not there yet
    at_once([(5.0, 1.0), (5.7, 4.0)], |(from, to)| jump(from, to));
}

#[test]
fn a_jump_near_the_end_plays_the_next_track_1062() {
    at_once([0.4, 1.5, 3.0], |from| jump(from, 4.5));
}

/// The track must not start by its beginning, and the next one follows it.
#[test]
fn a_track_opened_at_a_position_starts_there_1062() {
    let from = |start: fn(&Player)| {
        let mut p = Player::new(&[6.0, 3.0]);
        start(&p);
        p.wait_for(1, frames(3.0) - 1);
        assert_eq!(p.runs.len(), 2, "{:?}", p.runs);
        assert!(
            p.runs[0].first.abs_diff(frames(3.0)) <= 1152,
            "{:?}",
            p.runs
        );
        assert_eq!(p.runs[0].last + 1, frames(6.0));
        assert_eq!(p.specs, 1);
    };
    let starts: [fn(&Player); 2] = [
        // a jump that comes before the track is opened
        |p| {
            p.engine.play_queue(p.tracks.clone(), 0);
            p.engine.seek(3.0);
        },
        // the list of the last session, resumed (#837)
        |p| {
            p.engine.restore_queue(SavedQueue {
                tracks: p.tracks.clone().into(),
                index: Some(0),
                position_secs: 3.0,
                shuffle: false,
                repeat: RepeatMode::Off,
                shuffle_order: None,
            });
            p.engine.resume();
        },
    ];
    at_once(starts, from);
}

/// Without gapless a track is opened again: still whole, and only once.
#[test]
fn without_gapless_every_track_is_whole_1074() {
    at_once([RepeatMode::Off, RepeatMode::One], |repeat| {
        let mut p = Player::new(&[3.0, 3.0]);
        p.engine.apply_playback(&PlaybackSettings {
            gapless: false,
            ..Default::default()
        });
        p.engine.set_repeat(repeat);
        p.play();
        let second = u32::from(repeat == RepeatMode::Off);
        p.wait("two tracks", |p| {
            p.runs.len() >= 2 && p.runs[1].last + 1 == frames(3.0)
        });
        let want = [whole(0, 3.0), whole(second, 3.0)];
        assert_eq!(p.runs[..2], want, "{repeat:?}");
    });
}

#[test]
fn next_while_the_next_track_waits_plays_it_from_its_start_1074() {
    let mut p = Player::new(&[4.0, 3.0, 3.0]);
    p.play();
    p.wait_for(0, frames(3.2));
    p.engine.next();
    p.wait_for(1, frames(3.0) - 1);
    assert_eq!(p.runs.len(), 2, "{:?}", p.runs);
    assert_eq!(p.runs[1], whole(1, 3.0));
}

#[test]
fn a_list_changed_while_the_next_track_waits_is_followed_1074() {
    type Act = fn(&PlayerEngine, &[Track]);
    let changes: [(&str, Act, u32); 4] = [
        ("next track removed", |e, _| e.remove_queue_item(1), 2),
        ("play next", |e, t| e.enqueue_next(vec![t[2].clone()]), 2),
        (
            "list replaced",
            |e, t| e.replace_upcoming(vec![t[2].clone()]),
            2,
        ),
        ("tracks swapped", |e, _| e.move_queue_item(2, 1), 2),
    ];
    // the next track is opened, then already sent ahead of the listener
    at_once([1.5, 3.4], |at| {
        at_once(changes, |(name, act, follows)| {
            let mut p = Player::new(&[4.0, 3.0, 3.0]);
            p.play();
            p.wait_for(0, frames(at));
            act(&p.engine, &p.tracks.clone());
            p.wait_for(follows, frames(1.0));
            assert_eq!(p.index(), Some(1), "{name} at {at} s");
            p.wait_for(follows, frames(3.0) - 1);
            let case = format!("{name} at {at} s: {:?}", p.runs);
            let (first, rest) = p.runs.split_at(p.runs.partition_point(|r| r.track == 0));
            assert_eq!(
                first.last().map(|r| r.last + 1),
                Some(frames(4.0)),
                "{case}"
            );
            assert_eq!(rest.first(), Some(&whole(follows, 3.0)), "{case}");
        });
    });
}

#[test]
fn the_end_of_the_list_stops_after_the_last_frame_1074() {
    let mut p = Player::new(&[3.0, 3.0]);
    p.play();
    p.wait_for_the_end();
    assert_eq!(p.runs, [whole(0, 3.0), whole(1, 3.0)]);
}

fn crossfade(p: &Player, secs: f64) {
    p.engine.apply_playback(&PlaybackSettings {
        crossfade_secs: secs,
        ..Default::default()
    });
}

/// A track shorter than the fade, or than announced, froze the list for good.
#[test]
fn a_crossfade_with_a_short_track_goes_on_to_the_end_1074() {
    let s = |secs: f64| (frames(secs), frames(secs));
    let lists = [
        // a fade of half the short track (#1141), none after it: 7 + 2 + 5
        (
            "short in the middle",
            vec![s(8.0), s(2.0), s(5.0)],
            3.0,
            14.0,
        ),
        ("short at the end", vec![s(8.0), s(2.0)], 3.0, 9.0),
        (
            "shorter than announced",
            vec![(frames(4.5), frames(6.0)), s(4.0), s(4.0)],
            1.0,
            11.5,
        ),
    ];
    at_once(lists, |(name, lengths, fade, lasts)| {
        let mut p = Player::with_lengths(&lengths);
        crossfade(&p, fade);
        p.play();
        p.wait_for_the_end();
        // a fade starts on a packet: 1152 frames in a WAV file
        let heard: u32 = p.runs.iter().map(|r| r.last - r.first + 1).sum();
        let gap = heard.abs_diff(frames(lasts));
        assert!(gap <= 2 * 1152, "{name}: {heard} frames for {lasts} s");
    });
}

/// Automix: a jump lost in the worker's wait for a tempo left silence for good.
#[test]
fn two_jumps_in_a_short_automix_track_do_not_freeze_the_list_1074() {
    let mut p = Player::new(&[8.0, 8.0]);
    p.engine.apply_playback(&PlaybackSettings {
        automix: true,
        automix_max_secs: 2,
        ..Default::default()
    });
    p.play();
    p.wait_for(1, frames(4.0));
    p.engine.seek(1.0);
    std::thread::sleep(Duration::from_millis(500));
    p.engine.seek(2.0);
    p.wait_for_the_end();
}

/// The fade goes from the end of a track to the start of the next one, and no
/// track of the list is left out.
#[test]
fn a_crossfade_plays_every_track_of_the_list_1062() {
    let mut p = Player::new(&[5.0, 5.0, 5.0]);
    crossfade(&p, 1.0);
    p.play();
    p.wait_for_the_end();
    // what is heard alone, between two fades
    for track in 0..3 {
        let alone = p.runs.iter().filter(|r| r.track == track);
        let longest = alone.map(|r| r.last - r.first).max().unwrap_or(0);
        assert!(longest > frames(2.5), "track {track}: {longest} frames");
    }
}
