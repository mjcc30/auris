//! What the files of `tests/gapless_1074.rs` cannot show: a decoder that is slow
//! to end, that fails, or that answers after a jump.

use std::time::Instant;

use ringbuf::traits::{Consumer, Producer};

use super::super::tests::preload_test_engine;
use super::*;
use crate::decoder::{Chunk, ChunkData};
use crate::mixer::spawn_mixer;
use crate::output::{Prod, make_ring};

const NEXT: &str = "src://local/next.wav";
const SPEC: OutputSpec = OutputSpec {
    rate: 44_100,
    channels: 2,
    bits: 16,
    is_dsd_dop: false,
};

/// Decoder of a track, played by the test.
struct Decoder {
    ring: Prod,
    ended: Arc<AtomicBool>,
    cmd_rx: mpsc::Receiver<WorkerCmd>,
}

impl Decoder {
    fn new() -> (Self, WorkerHandle, Cons) {
        let (ring, cons) = make_ring(16);
        let (_, msg_rx) = mpsc::channel();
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
        };
        (decoder, handle, cons)
    }

    /// Two frames of this level.
    fn push(&mut self, level: f32) {
        let data = ChunkData::F32(vec![level; 4]);
        let chunk = Chunk {
            generation: 0,
            data,
        };
        assert!(self.ring.try_push(chunk).is_ok());
    }
}

struct Scene {
    engine: Engine,
    /// Output ring, read by the test as the listener.
    out: Cons,
    current: Decoder,
}

impl Scene {
    /// A track is playing, the next one is being opened.
    fn new() -> Self {
        let mut engine = preload_test_engine(NEXT);
        let (current, worker, cons) = Decoder::new();
        let (mixer, out) = spawn_mixer(engine.generation.clone(), 16, engine.frames_out.clone());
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
        Self {
            engine,
            out,
            current,
        }
    }

    /// The next track is opened: `Ready`.
    fn ready(&mut self) -> Decoder {
        let (next, worker, cons) = Decoder::new();
        self.engine.pending_next = Some(PendingNext {
            worker,
            index: 1,
            uri: NEXT.into(),
            ready: None,
            queued: None,
        });
        self.engine.handle_pending_msg(WorkerMsg::Ready {
            spec: SPEC,
            meta: Box::default(),
            duration: Some(10.0),
            cons,
        });
        next
    }

    fn until(what: &str, mut done: impl FnMut() -> bool) {
        let deadline = Instant::now() + Duration::from_secs(10);
        while !done() {
            assert!(Instant::now() < deadline, "{what}");
            std::thread::sleep(Duration::from_millis(1));
        }
    }

    /// Levels heard, until `count` pieces came out.
    fn listen(&mut self, count: usize) -> Vec<f32> {
        let mut heard = Vec::new();
        Self::until("no sound", || {
            while let Some(chunk) = self.out.try_pop() {
                let ChunkData::F32(v) = chunk.data else {
                    panic!("not PCM")
                };
                self.engine.frames_out.fetch_add(2, Ordering::SeqCst);
                heard.push(v[0]);
            }
            heard.len() >= count
        });
        heard
    }

    fn shown(&self) -> Option<usize> {
        lock::read(&self.engine.state).queue_index
    }

    fn sent(&self) -> bool {
        self.engine
            .queued()
            .is_some_and(|q| q.handover.taken_at().is_some())
    }
}

impl Drop for Scene {
    fn drop(&mut self) {
        self.engine.stop_playback();
    }
}

#[test]
fn a_track_slow_to_end_keeps_the_next_one_waiting_1074() {
    let mut s = Scene::new();
    s.current.push(0.1);
    let mut next = s.ready();
    next.push(0.9);
    // the ring runs dry, longer than announced: nothing says that it is over
    assert_eq!(s.listen(1), [0.1]);
    s.current.push(0.2);
    assert_eq!(s.listen(1), [0.2]);
    s.current.push(0.3);
    s.current.ended.store(true, Ordering::SeqCst);
    assert_eq!(s.listen(2), [0.3, 0.9]);
}

#[test]
fn the_title_changes_when_the_next_track_is_heard_1074() {
    let mut s = Scene::new();
    s.current.push(0.1);
    s.current.ended.store(true, Ordering::SeqCst);
    let mut next = s.ready();
    next.push(0.9);
    Scene::until("never sent", || s.sent());
    s.engine.follow_queued();
    assert_eq!(s.shown(), Some(0), "sent, not heard yet");
    // the end of the first track must not end the playback
    s.engine.handle_worker_msg(WorkerMsg::EndOfTrack);
    assert_eq!(s.listen(2), [0.1, 0.9]);
    // paused just after: the title follows, the pause stays
    lock::write(&s.engine.state).status = PlayStatus::Paused;
    s.engine.follow_queued();
    assert_eq!(s.shown(), Some(1));
    assert_eq!(lock::read(&s.engine.state).status, PlayStatus::Paused);
    assert!(!s.engine.pending_eot);
    // the counters say where the listener is in the new track
    assert_eq!(s.engine.frames_out.load(Ordering::SeqCst), 2);
    let position = s.engine.mixer.as_ref().and_then(|m| m.position());
    assert_eq!(position, Some(2));
}

#[test]
fn a_track_that_fails_near_its_end_is_followed_by_the_next_one_1074() {
    // it fails while the next one waits, then while it is still opening
    for ready_first in [true, false] {
        let mut s = Scene::new();
        s.engine.pending_uri = Some("src://local/current.wav".into());
        s.current.push(0.1);
        let early = ready_first.then(|| s.ready());
        s.current.ended.store(true, Ordering::SeqCst);
        s.engine
            .handle_worker_msg(WorkerMsg::Error("decode: cut".into()));
        let mut next = early.unwrap_or_else(|| s.ready());
        next.push(0.9);
        assert!(s.engine.pending_skip.is_none(), "no wait, no skip");
        assert_eq!(s.listen(2), [0.1, 0.9]);
        s.engine.follow_queued();
        assert_eq!(s.shown(), Some(1));
    }
}

#[test]
fn a_next_track_without_any_sound_does_not_block_the_list_1074() {
    let mut s = Scene::new();
    s.current.push(0.1);
    s.current.ended.store(true, Ordering::SeqCst);
    let next = s.ready();
    next.ended.store(true, Ordering::SeqCst);
    Scene::until("never sent", || s.sent());
    s.engine.follow_queued();
    assert_eq!(s.shown(), Some(0), "the first one is still to be heard");
    assert_eq!(s.listen(1), [0.1]);
    s.engine.follow_queued();
    assert_eq!(s.shown(), Some(1));
}

#[test]
fn an_end_told_before_a_jump_is_ignored_1062() {
    let mut s = Scene::new();
    s.current.push(0.1);
    s.current.ended.store(true, Ordering::SeqCst);
    let next = s.ready();
    Scene::until("never sent", || s.sent());
    s.engine.seek(4.0);
    // the next track is given up, the current one goes on from there
    assert!(s.engine.pending_next.is_none());
    assert!(matches!(next.cmd_rx.try_recv(), Ok(WorkerCmd::Stop)));
    let generation = s.engine.generation.load(Ordering::SeqCst);
    let cmd = s.current.cmd_rx.try_recv();
    assert!(matches!(cmd, Ok(WorkerCmd::Seek(at, g)) if at == 4.0 && g == generation));

    s.engine.handle_worker_msg(WorkerMsg::EndOfTrack);
    s.engine.maybe_preload();
    assert!(!s.engine.pending_eot, "said before the jump");
    assert!(s.engine.pending_next.is_none(), "the jump is not done");
    s.engine.handle_worker_msg(WorkerMsg::Seeked(4.0));
    s.engine.handle_worker_msg(WorkerMsg::EndOfTrack);
    assert!(s.engine.pending_eot);
}

/// After a jump, the sound can end seconds before the announced length: what is
/// left in the ring hides the opening of the next track.
#[test]
fn the_next_track_opens_as_soon_as_the_decoder_ended_1074() {
    let mut s = Scene::new();
    lock::write(&s.engine.state).duration_secs = 60.0;
    s.current.push(0.1);
    Scene::until("never sent", || {
        s.engine.mixer.as_ref().unwrap().position() == Some(2)
    });
    s.engine.maybe_preload();
    assert!(s.engine.pending_next.is_none(), "far from the end");
    s.current.ended.store(true, Ordering::SeqCst);
    // a track that failed is followed after the wait of #832
    s.engine.pending_skip = Some(Instant::now());
    s.engine.maybe_preload();
    assert!(s.engine.pending_next.is_none(), "failed, not over");
    s.engine.pending_skip = None;
    s.engine.maybe_preload();
    assert!(s.engine.pending_next.is_some());
}

/// The engine closed a next track nearly opened, to open it again.
#[test]
fn a_next_track_still_opening_is_waited_for_1074() {
    let mut s = Scene::new();
    s.engine.handle_worker_msg(WorkerMsg::EndOfTrack);
    assert!(s.engine.must_advance(), "nothing is being opened");
    let (_next, worker, _cons) = Decoder::new();
    s.engine.pending_next = Some(PendingNext {
        worker,
        index: 1,
        uri: NEXT.into(),
        ready: None,
        queued: None,
    });
    assert!(!s.engine.must_advance());
    // it fails to open: the usual way takes over
    s.engine.handle_pending_msg(WorkerMsg::Error("gone".into()));
    assert!(s.engine.must_advance());
    // never while paused
    lock::write(&s.engine.state).status = PlayStatus::Paused;
    assert!(!s.engine.must_advance());
}

/// The end of the first track, told before the fade starts, is not the one of
/// the next track.
#[test]
fn a_fade_forgets_the_end_of_the_track_before_1074() {
    let mut s = Scene::new();
    s.engine.crossfade_ms.store(1_000, Ordering::SeqCst);
    s.engine.handle_worker_msg(WorkerMsg::EndOfTrack);
    let _next = s.ready();
    assert_eq!(s.shown(), Some(1));
    assert!(!s.engine.pending_eot);
}

#[test]
fn the_next_track_removed_from_the_list_never_plays_1074() {
    let mut s = Scene::new();
    s.current.push(0.1);
    let mut next = s.ready();
    next.push(0.9);
    s.engine.handle_command(Command::RemoveQueueItems(1..2));
    s.engine.follow_queued();
    assert!(s.engine.pending_next.is_none());
    s.current.push(0.2);
    s.current.ended.store(true, Ordering::SeqCst);
    assert_eq!(s.listen(2), [0.1, 0.2]);
    // nothing waits any more: the end of the list is seen
    let mixer = s.engine.mixer.as_ref().unwrap();
    Scene::until("never drained", || mixer.drained.load(Ordering::SeqCst));
    assert!(s.out.try_pop().is_none());
}
