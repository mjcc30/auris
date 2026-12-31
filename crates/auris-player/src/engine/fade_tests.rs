//! What is left of the first track of a crossfade, when each decoder is played by
//! the test.

use std::time::Instant;

use ringbuf::traits::{Consumer, Producer};

use super::super::tests::preload_test_engine;
use super::*;
use crate::decoder::{Chunk, ChunkData};
use crate::mixer::spawn_mixer;
use crate::output::{Cons, Prod, make_ring};

const NEXT: &str = "src://local/next.wav";
/// Length of a chunk of the test, in frames.
const CHUNK: usize = 4_410;

struct Decoder {
    ring: Prod,
    ended: Arc<AtomicBool>,
    cmd_rx: mpsc::Receiver<WorkerCmd>,
    // never read: a worker whose engine is gone stops
    _msg_tx: mpsc::Sender<WorkerMsg>,
    generation: u64,
}

impl Decoder {
    fn new() -> (Self, WorkerHandle, Cons) {
        let (ring, cons) = make_ring(256);
        let (_msg_tx, msg_rx) = mpsc::channel();
        let (cmd_tx, cmd_rx) = mpsc::channel();
        let ended = Arc::<AtomicBool>::default();
        let handle = WorkerHandle {
            msg_rx,
            cmd_tx,
            join: None,
            ended: ended.clone(),
            opening: Arc::default(),
        };
        let decoder = Self {
            ring,
            ended,
            cmd_rx,
            _msg_tx,
            generation: 0,
        };
        (decoder, handle, cons)
    }

    /// `secs` of this level.
    fn push(&mut self, level: f32, secs: f64) {
        for _ in 0..(secs * 10.0).round() as usize {
            let chunk = Chunk {
                generation: self.generation,
                data: ChunkData::F32(vec![level; CHUNK * 2]),
            };
            assert!(self.ring.try_push(chunk).is_ok());
        }
    }

    fn stopped(&self) -> bool {
        matches!(self.cmd_rx.try_recv(), Ok(WorkerCmd::Stop))
    }
}

/// The next track is opened, with its first 5 s decoded: `Ready`.
fn open_next(engine: &mut Engine) -> Decoder {
    let (mut next, worker, cons) = Decoder::new();
    next.push(0.0, 5.0);
    engine.pending_next = Some(PendingNext {
        worker,
        index: 1,
        uri: NEXT.into(),
        ready: None,
        queued: None,
    });
    engine.handle_pending_msg(WorkerMsg::Ready {
        spec: OutputSpec {
            rate: 44_100,
            channels: 2,
            bits: 16,
            is_dsd_dop: false,
        },
        meta: Box::default(),
        duration: Some(10.0),
        cons,
    });
    next
}

struct Scene {
    engine: Engine,
    out: Cons,
    first: Decoder,
    next: Decoder,
}

impl Scene {
    /// A track of 10 s plays, the next one was opened: fade of 3 s. `next` has
    /// its first 5 s, `first` what the test gives it.
    fn new() -> Self {
        let mut engine = preload_test_engine(NEXT);
        engine.crossfade_ms.store(3_000, Ordering::SeqCst);
        let (first, worker, cons) = Decoder::new();
        let (mixer, out) = spawn_mixer(engine.generation.clone(), 256, engine.frames_out.clone());
        mixer.send(MixerCmd::SetSource {
            cons,
            channels: 2,
            rate: 44_100,
        });
        if let Some(old) = engine.mixer.replace(mixer) {
            old.stop();
        }
        engine.worker = Some(worker);
        engine.opened = true;
        let next = open_next(&mut engine);
        Self {
            engine,
            out,
            first,
            next,
        }
    }

    /// One round of the engine loop, after the listener heard what was sent.
    fn round(&mut self) {
        while let Some(chunk) = self.out.try_pop() {
            let frames = chunk.data.frames(2) as u64;
            self.engine.frames_out.fetch_add(frames, Ordering::SeqCst);
        }
        self.engine.maybe_finalize_pending();
        self.engine.follow_queued();
        self.engine.release_faded();
    }

    fn until(&mut self, what: &str, done: impl Fn(&Self) -> bool) {
        let deadline = Instant::now() + Duration::from_secs(10);
        while !done(self) {
            assert!(Instant::now() < deadline, "{what}");
            std::thread::sleep(Duration::from_millis(1));
            self.round();
        }
    }

    /// The listener hears the sound up to `secs`, and no chunk more: `round`
    /// may take a whole second at once.
    fn hear(&mut self, secs: f64) {
        let deadline = Instant::now() + Duration::from_secs(10);
        while self.position() < secs {
            assert!(Instant::now() < deadline, "no sound");
            match self.out.try_pop() {
                Some(chunk) => {
                    let frames = chunk.data.frames(2) as u64;
                    self.engine.frames_out.fetch_add(frames, Ordering::SeqCst);
                }
                None => std::thread::sleep(Duration::from_millis(1)),
            }
        }
    }

    fn position(&self) -> f64 {
        self.engine.frames_out.load(Ordering::SeqCst) as f64 / 44_100.0
    }

    fn shown(&self) -> Option<usize> {
        lock::read(&self.engine.state).queue_index
    }
}

impl Drop for Scene {
    fn drop(&mut self) {
        self.engine.stop_playback();
    }
}

#[test]
fn the_first_track_is_closed_with_the_end_of_the_fade_1081() {
    let mut s = Scene::new();
    s.first.push(0.5, 8.0);
    s.until("the fade never started", |s| s.shown() == Some(1));
    // half of the fade: what is missing is waited for
    std::thread::sleep(Duration::from_millis(100));
    s.round();
    assert!(s.engine.fading.is_some());
    assert!(!s.first.stopped(), "closed during the fade");
    s.first.push(0.5, 2.0);
    s.until("never closed", |s| s.engine.fading.is_none());
    assert!(s.first.stopped());
    assert!(!s.next.stopped());
}

/// Its last frames are mixed, then the next track is alone.
#[test]
fn a_first_track_that_ends_early_does_not_hold_the_fade_1081() {
    let mut s = Scene::new();
    s.first.push(0.5, 8.0);
    s.first.ended.store(true, Ordering::SeqCst);
    s.until("the fade never started", |s| s.shown() == Some(1));
    s.until("never closed", |s| s.engine.fading.is_none());
    assert!(s.first.stopped());
}

#[test]
fn nothing_of_the_first_track_is_left_after_a_command_1081() {
    for cmd in [Command::Stop, Command::Next, Command::Seek(1.0)] {
        let mut s = Scene::new();
        s.first.push(0.5, 8.0);
        s.until("the fade never started", |s| s.shown() == Some(1));
        let name = format!("{cmd:?}");
        // in the middle of a slow download: nobody waits for its end
        let slow = std::thread::spawn(|| std::thread::sleep(Duration::from_secs(2)));
        s.engine.fading.as_mut().unwrap().join = Some(slow);
        let asked = Instant::now();
        s.engine.run_command(cmd);
        assert!(asked.elapsed() < Duration::from_secs(1), "{name} is late");
        assert!(s.engine.fading.is_none(), "{name}");
        assert!(s.first.stopped(), "{name}");
    }
}

#[test]
fn the_state_goes_on_with_the_first_track_until_the_fade_1078() {
    let mut s = Scene::new();
    assert_eq!(s.shown(), Some(0), "opened, not heard yet");
    s.first.push(0.5, 10.0);
    s.until("the fade never started", |s| s.shown() == Some(1));
    // one chunk is what the test hears at once: 2 s at most are sent ahead
    assert!(s.position() <= 2.1, "{}", s.position());
    s.until("never closed", |s| s.engine.fading.is_none());
    let mixer = s.engine.mixer.as_ref().unwrap();
    assert!(
        mixer.position().unwrap() >= 3 * 44_100,
        "counted from its start"
    );
}

/// The list changes when the next track is waiting, then when its first notes
/// are already sent: the first track goes on from where the listener is.
#[test]
fn a_next_track_removed_before_it_is_heard_leaves_the_first_one_1078() {
    for sent in [false, true] {
        let mut s = Scene::new();
        s.first.push(0.5, if sent { 10.0 } else { 6.0 });
        let heard = if sent { 5.5 } else { 4.5 };
        s.hear(heard);
        if sent {
            let deadline = Instant::now() + Duration::from_secs(10);
            let pushed = &s.engine.mixer.as_ref().unwrap().frames_pushed;
            while pushed.load(Ordering::SeqCst) <= 7 * 44_100 {
                assert!(Instant::now() < deadline, "never sent");
                std::thread::sleep(Duration::from_millis(1));
            }
        }
        s.engine.handle_command(Command::RemoveQueueItems(1..2));
        s.engine.follow_queued();
        assert_eq!(s.shown(), Some(0));
        assert!(s.engine.pending_next.is_none());
        assert!(s.next.stopped());
        let jump = s.first.cmd_rx.try_recv();
        assert_eq!(
            sent,
            matches!(jump, Ok(WorkerCmd::Seek(at, 1)) if at >= heard)
        );
        // the mixer is back on the first track, and nothing of the other is left
        s.first.generation = u64::from(sent);
        while s.out.try_pop().is_some() {}
        s.first.push(0.25, 0.1);
        let deadline = Instant::now() + Duration::from_secs(10);
        loop {
            assert!(Instant::now() < deadline, "the first track is lost");
            if let Some(chunk) = s.out.try_pop() {
                let ChunkData::F32(v) = &chunk.data else {
                    panic!("not PCM")
                };
                if chunk.generation == u64::from(sent) && v[0] == 0.25 {
                    break;
                }
                s.engine
                    .frames_out
                    .fetch_add(CHUNK as u64, Ordering::SeqCst);
            }
        }
    }
}

/// Automix between tracks of 100 and 104 beats, both already analysed once.
fn automix_scene() -> Scene {
    let mut s = Scene::new();
    s.engine.drop_next();
    s.engine.automix_on.store(true, Ordering::SeqCst);
    s.engine.automix_max_ms.store(3_000, Ordering::SeqCst);
    let current = "src://local/current.wav".to_string();
    s.engine.pending_uri = Some(current.clone());
    {
        let mut bpm = lock::lock(&s.engine.bpm);
        bpm.insert(current, 100.0);
        bpm.insert(NEXT.into(), 104.0);
    }
    s.next = open_next(&mut s.engine);
    s.first.push(0.5, 10.0);
    s
}

/// Automix plays the next track slower or faster: its length and the jumps in it
/// follow what is heard.
#[test]
fn a_stretched_track_has_the_length_that_is_heard_1078() {
    let mut s = automix_scene();
    s.engine.handle_pending_msg(WorkerMsg::Bpm(Some(104.0)));
    s.until("the fade never started", |s| s.shown() == Some(1));
    let length = lock::read(&s.engine.state).duration_secs;
    assert!((length - 10.4).abs() < 1e-9, "{length}");
    s.engine.seek(5.2);
    let jump = s.next.cmd_rx.try_iter().find_map(|c| match c {
        WorkerCmd::Seek(at, _) => Some(at),
        _ => None,
    });
    assert!(jump.is_some_and(|at| (at - 5.0).abs() < 1e-9), "{jump:?}");
}

/// The fade starts before the end of the analysis: the decoder takes no tempo.
#[test]
fn a_track_not_analysed_yet_keeps_its_length_1078() {
    let mut s = automix_scene();
    s.hear(7.0);
    s.engine.maybe_finalize_pending();
    s.until("the fade never started", |s| s.shown() == Some(1));
    assert_eq!(lock::read(&s.engine.state).duration_secs, 10.0);
}

/// The first track is over and the next one opens at the same moment: the list
/// may have changed since it was chosen.
#[test]
fn a_list_changed_while_the_next_track_opens_is_followed_1082() {
    let other = || Track::new("src://local/other.wav".into(), "other".into());
    for removed in [true, false] {
        let mut s = Scene::new();
        s.engine.drop_next();
        {
            let mut st = lock::write(&s.engine.state);
            if removed {
                st.queue.remove(1..2);
            }
            st.queue.insert(0, vec![other()]);
            st.queue_index = Some(1);
        }
        s.engine.handle_worker_msg(WorkerMsg::EndOfTrack);
        s.next = open_next(&mut s.engine);
        let st = lock::read(&s.engine.state).clone();
        if removed {
            assert_eq!(st.queue_index, Some(1), "a removed track is played");
            assert!(s.next.stopped());
            assert!(s.engine.pending_next.is_none(), "the list goes on");
        } else {
            assert_eq!(st.queue_index, Some(2));
            assert_eq!(st.current.map(|t| t.uri).as_deref(), Some(NEXT));
        }
    }
}

/// Shorter than announced: the start of the fade never comes.
#[test]
fn automix_follows_a_track_that_ends_early_1082() {
    let mut s = automix_scene();
    s.engine.maybe_finalize_pending();
    assert!(!s.engine.next_is_queued(), "far from the fade");
    s.engine.handle_worker_msg(WorkerMsg::EndOfTrack);
    s.until("never started", |s| s.shown() == Some(1));
}

/// A jump to the very end is refused by the decoder, which then says that the
/// track is over: the next one was skipped 5 s after its start.
#[test]
fn a_failed_first_track_does_not_skip_the_next_one_1082() {
    let mut s = Scene::new();
    s.engine.drop_next();
    s.engine.pending_uri = Some("src://local/current.wav".into());
    s.engine
        .handle_worker_msg(WorkerMsg::Error("seek: out of range".into()));
    assert!(s.engine.pending_skip.is_some());
    s.engine.handle_worker_msg(WorkerMsg::EndOfTrack);
    s.next = open_next(&mut s.engine);
    assert_eq!(s.shown(), Some(1));
    assert!(s.engine.pending_skip.is_none(), "about the other track");
    // the same failure at the next turn of the list is a new one
    assert!(s.engine.error_streak.is_empty());
}

/// The next track opens and breaks between two looks of the engine: it is
/// already in the mixer when the failure is read.
#[test]
fn a_failure_told_with_the_opening_waits_for_its_turn_1082() {
    let mut s = Scene::new();
    s.engine.drop_next();
    let (mut next, worker, cons) = Decoder::new();
    next.push(0.9, 1.0);
    next.ended.store(true, Ordering::SeqCst);
    let ready = WorkerMsg::Ready {
        spec: s.engine.cur_spec.unwrap(),
        meta: Box::default(),
        duration: Some(10.0),
        cons,
    };
    next._msg_tx.send(ready).unwrap();
    let failure = WorkerMsg::Error("decode: cut".into());
    next._msg_tx.send(failure).unwrap();
    s.engine.pending_next = Some(PendingNext {
        worker,
        index: 1,
        uri: NEXT.into(),
        ready: None,
        queued: None,
    });
    s.engine.read_workers();
    assert!(s.engine.next_is_queued(), "played under the wrong title");
    s.first.push(0.5, 10.0);
    s.until("the fade never started", |s| s.shown() == Some(1));
    s.engine.read_workers();
    assert!(s.engine.pending_skip.is_some(), "its failure is lost");
}

/// Opened while the listener pauses, the next track was thrown away, to be
/// downloaded again after the pause.
#[test]
fn a_next_track_opened_during_a_pause_waits_1141() {
    let mut s = Scene::new();
    s.engine.drop_next();
    lock::write(&s.engine.state).status = PlayStatus::Paused;
    s.next = open_next(&mut s.engine);
    assert!(s.engine.next_is_queued());
    assert!(!s.next.stopped());
    lock::write(&s.engine.state).status = PlayStatus::Playing;
    s.first.push(0.5, 10.0);
    s.until("the fade never started", |s| s.shown() == Some(1));
}

/// Only what comes from a server is opened early: a file of this machine is as
/// before, and a sound card would be played as late as it was opened early.
#[test]
fn only_a_server_is_opened_early_1141() {
    let disk = auris_core::Source::new_local("disk", ".");
    let file = format!("src://{}/a.flac", disk.id);
    let card = r#"{"id":"in","name":"in","enabled":true,"kind":"linein"}"#;
    let card = serde_json::from_str(card).unwrap();
    let sources = Arc::new(SourcesManager::new(vec![disk, card]).unwrap());
    // `left` seconds before the end of a track of 60 s, crossfade of 3 s
    let opened = |uri: &str, left: u64| {
        let mut engine = preload_test_engine(uri);
        engine.sources = sources.clone();
        engine.crossfade_ms.store(3_000, Ordering::SeqCst);
        lock::write(&engine.state).duration_secs = 60.0;
        let sent = &engine.mixer.as_ref().unwrap().frames_pushed;
        sent.store((60 - left) * 44_100, Ordering::SeqCst);
        engine.maybe_preload();
        let opened = engine.pending_next.is_some();
        engine.stop_playback();
        opened
    };
    assert!(!opened(&file, 5));
    assert!(opened(&file, 4));
    assert!(!opened("src://in/line", 5));
    assert!(!opened("http://127.0.0.1:9/a.flac", 14));
    assert!(opened("http://127.0.0.1:9/a.flac", 13));
}

/// The next track is in the middle of a slow download.
#[test]
fn nobody_waits_for_the_next_track_given_up_1078() {
    for cmd in [Command::Seek(1.0), Command::RemoveQueueItems(1..2)] {
        let mut s = Scene::new();
        let slow = std::thread::spawn(|| std::thread::sleep(Duration::from_secs(2)));
        s.engine.pending_next.as_mut().unwrap().worker.join = Some(slow);
        let name = format!("{cmd:?}");
        let asked = Instant::now();
        s.engine.run_command(cmd);
        s.engine.follow_queued();
        assert!(asked.elapsed() < Duration::from_secs(1), "{name} is late");
        assert!(s.engine.pending_next.is_none(), "{name}");
        assert!(s.next.stopped(), "{name}");
    }
}

/// The decoder of the current track is in the middle of a slow download.
#[test]
fn stop_and_next_do_not_wait_for_a_slow_download_1078() {
    for cmd in [Command::Stop, Command::Next] {
        let mut s = Scene::new();
        let slow = std::thread::spawn(|| std::thread::sleep(Duration::from_secs(2)));
        s.engine.worker.as_mut().unwrap().join = Some(slow);
        let name = format!("{cmd:?}");
        let asked = Instant::now();
        s.engine.run_command(cmd);
        assert!(asked.elapsed() < Duration::from_secs(1), "{name} is late");
        assert!(s.first.stopped(), "{name}");
    }
}
