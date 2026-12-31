//! Ring-side helpers of the decode worker: blocking push, commands carried
//! across a full ring, automix hold, and the pre-roll `Ready` gate.

use std::sync::mpsc;
use std::time::Duration;

use ringbuf::traits::{Observer, Producer};

use super::{UntilEnd, WorkerCmd, WorkerMsg};
use crate::decoder::{Chunk, Decoder, OutputSpec, TrackMeta};
use crate::output::{Cons, Prod};

/// Pushes a chunk into the ring, blocking until success; returns false
/// if a Stop (or the disconnection) arrives while waiting. A non-Stop command
/// received while blocked is NOT swallowed (#561): it is handed back via
/// `carried` and the in-flight chunk is dropped (it predates a seek).
pub(in crate::engine) fn push_blocking(
    prod: &mut Prod,
    mut chunk: Chunk,
    cmd_rx: &mpsc::Receiver<WorkerCmd>,
    carried: &mut Option<WorkerCmd>,
) -> bool {
    loop {
        match prod.try_push(chunk) {
            Ok(()) => return true,
            Err(c) => {
                chunk = c;
                match cmd_rx.try_recv() {
                    Ok(WorkerCmd::Stop) | Err(mpsc::TryRecvError::Disconnected) => return false,
                    // too late to stretch, and no jump: the chunk stays
                    Ok(WorkerCmd::SetTempoRatio(_)) => {}
                    Ok(other) => {
                        *carried = Some(other);
                        return true;
                    }
                    Err(mpsc::TryRecvError::Empty) => {}
                }
                std::thread::sleep(Duration::from_millis(2));
            }
        }
    }
}

/// Applies a command, also one that arrived while the ring was full (#561) — a
/// seek right after play must reach the decoder, not be dropped. Returns false
/// on Stop.
pub(in crate::engine) fn apply_cmd(
    cmd: WorkerCmd,
    decoder: &mut UntilEnd<impl Fn() -> auris_core::Result<Box<dyn Decoder>>>,
    msg_tx: &mpsc::Sender<WorkerMsg>,
    gain: &mut f32,
    automix: &mut bool,
    generation: &mut u64,
) -> bool {
    match cmd {
        WorkerCmd::Stop => false,
        WorkerCmd::Seek(s, g) => {
            *generation = g;
            if let Err(e) = decoder.seek(s) {
                let _ = msg_tx.send(WorkerMsg::Error(format!("seek: {e}")));
            }
            let _ = msg_tx.send(WorkerMsg::Seeked(s));
            true
        }
        WorkerCmd::SetGain(g) => {
            *gain = g;
            true
        }
        WorkerCmd::SetAutomix => {
            *automix = true;
            true
        }
        WorkerCmd::SetTempoRatio(_) => {
            *automix = false;
            true
        }
    }
}

/// Waits for the engine's tempo_ratio after sending the BPM (automix, #121).
/// Ok(Some(r)) = ratio received, Ok(None) = no ratio, Err = Stop/disconnect.
/// Another command ends the wait: it is handed back via `carried` (a jump lost
/// here left the engine waiting for it, silent for good, #1074).
pub(in crate::engine) fn wait_tempo_ratio(
    cmd_rx: &mpsc::Receiver<WorkerCmd>,
    wait: Duration,
    carried: &mut Option<WorkerCmd>,
) -> Result<Option<f64>, ()> {
    match cmd_rx.recv_timeout(wait) {
        Ok(WorkerCmd::SetTempoRatio(r)) => Ok(Some(r)),
        Ok(WorkerCmd::Stop) | Err(mpsc::RecvTimeoutError::Disconnected) => Err(()),
        Ok(other) => {
            *carried = Some(other);
            Ok(None)
        }
        Err(mpsc::RecvTimeoutError::Timeout) => Ok(None),
    }
}

/// Flushes the held chunks into the ring, through the stretcher if active.
/// Stops at a command to apply: what is left comes before the jump.
pub(in crate::engine) fn flush_hold(
    hold: &mut Vec<Chunk>,
    stretch: &mut Option<crate::automix::WsolaStream>,
    prod: &mut Prod,
    cmd_rx: &mpsc::Receiver<WorkerCmd>,
    generation: u64,
    carried: &mut Option<WorkerCmd>,
    ready: &mut ReadyGate,
) -> bool {
    for chunk in hold.drain(..) {
        if carried.is_some() {
            break;
        }
        let chunk = match (stretch.as_mut(), chunk.data) {
            (Some(st), crate::decoder::ChunkData::F32(v)) => {
                st.push(&v);
                let out = st.pull(v.len());
                if out.is_empty() {
                    continue;
                }
                Chunk {
                    generation,
                    data: crate::decoder::ChunkData::F32(out),
                }
            }
            (_, data) => Chunk { generation, data },
        };
        if !ready.before_push(prod) || !push_blocking(prod, chunk, cmd_rx, carried) {
            return false;
        }
    }
    true
}

pub(in crate::engine) fn preroll_satisfied(
    pushed_frames: usize,
    required_frames: usize,
    track_finished: bool,
) -> bool {
    pushed_frames >= required_frames || track_finished
}

/// Frames to buffer before announcing `Ready` (#578): 2 s for a played (not
/// prefetched) Archive stream. No cap needed: `ReadyGate::before_push` releases
/// `Ready` as soon as the ring is full.
pub(in crate::engine) fn preroll_frames(prefetch: bool, archive_preroll: bool, rate: u32) -> usize {
    if prefetch || !archive_preroll {
        return 0;
    }
    rate as usize * 2
}

/// Holds the `WorkerMsg::Ready` payload until the pre-roll is buffered (#578).
pub(in crate::engine) struct ReadyGate {
    pub(in crate::engine) msg_tx: mpsc::Sender<WorkerMsg>,
    pub(in crate::engine) spec: OutputSpec,
    pub(in crate::engine) duration: Option<f64>,
    pub(in crate::engine) preroll_frames: usize,
    pub(in crate::engine) pending: Option<(Box<TrackMeta>, Cons)>,
}

impl ReadyGate {
    /// Sends `Ready` at most once, as soon as `pushed_frames` covers the
    /// pre-roll or `force` is set (track fully decoded, ring full). Returns
    /// false when the engine dropped the receiver: the worker must stop.
    pub(in crate::engine) fn poll(&mut self, pushed_frames: usize, force: bool) -> bool {
        if !preroll_satisfied(pushed_frames, self.preroll_frames, force) {
            return true;
        }
        let Some((meta, cons)) = self.pending.take() else {
            return true;
        };
        self.msg_tx
            .send(WorkerMsg::Ready {
                spec: self.spec,
                meta,
                duration: self.duration,
                cons,
            })
            .is_ok()
    }

    /// Must run before every push into the ring. Chunks are decoder packets
    /// (1152 frames in MP3, 128..1024 in Vorbis), so the ring can fill before
    /// the pre-roll: a full ring is the longest pre-roll possible, and holding
    /// the consumer back would block the push forever.
    pub(in crate::engine) fn before_push(&mut self, prod: &Prod) -> bool {
        self.poll(0, prod.is_full())
    }
}
