//! What is left of the first track of a crossfade, when each decoder is played by
//! the test.

use std::time::Instant;

use ringbuf::traits::{Consumer, Producer};

use super::super::tests::preload_test_engine;
use super::*;
use crate::decoder::{Chunk, ChunkData};
use crate::mixer::spawn_mixer;
use crate::output::{Prod, make_ring};

const NEXT: &str = "src://local/next.wav";
/// Length of a chunk of the test, in frames.
const CHUNK: usize = 4_410;

struct Decoder {
    ring: Prod,
    ended: Arc<AtomicBool>,
    cmd_rx: mpsc::Receiver<WorkerCmd>,
    // never read: a worker whose engine is gone stops
    _msg_tx: mpsc::Sender<WorkerMsg>,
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
        };
        let decoder = Self {
            ring,
            ended,
            cmd_rx,
            _msg_tx,
        };
        (decoder, handle, cons)
    }

    /// `secs` of this level.
    fn push(&mut self, level: f32, secs: f64) {
        for _ in 0..(secs * 10.0).round() as usize {
            let chunk = Chunk {
                generation: 0,
                data: ChunkData::F32(vec![level; CHUNK * 2]),
            };
            assert!(self.ring.try_push(chunk).is_ok());
        }
    }

    fn stopped(&self) -> bool {
        matches!(self.cmd_rx.try_recv(), Ok(WorkerCmd::Stop))
    }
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
