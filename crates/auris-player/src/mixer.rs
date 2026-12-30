//! Chained fade (crossfade) between two tracks — "mixer" thread placed between
//! the decode worker and the output ring consumed by the audio callback.
//!
//! - Normal mode: forwards the chunks of the current source as-is
//!   (chunks of a stale generation — seek, track change — are
//!   dropped).
//! - Crossfade mode: when the engine preloads the next track, it sends
//!   [`MixerCmd::StartCrossfade`]; the mixer then overlays the end of track
//!   A and the start of track B with an *equal-power* curve
//!   (`cos`/`sin`), frame by frame, and pushes the mix into the output ring
//!   with the current generation (the audio callback sees no seam).
//! - Gapless mode: [`MixerCmd::PlayNext`] leaves the next track waiting until
//!   the current one is really over, whatever length it announced (#1074).
//! - [`MixerHandle::frames_pushed`] counts the frames of the current source
//!   pushed into the output ring: this is the "source position" used
//!   by the engine to trigger the preload at `duration - crossfade`.

use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, mpsc};
use std::thread::JoinHandle;
use std::time::Duration;

use ringbuf::traits::{Consumer, Observer, Producer};

use crate::decoder::{Chunk, ChunkData};
use crate::output::{Cons, Prod, make_ring};

mod fade;
mod handover;
use fade::Xf;
pub use handover::Handover;

/// Commands sent to the mixer thread.
pub enum MixerCmd {
    /// New main source (track A), no fade. `channels` is used for
    /// frame counting, `rate` for real-time pacing (2 s margin).
    /// The counter is reset to zero.
    SetSource {
        cons: Cons,
        channels: usize,
        rate: u32,
    },
    /// Starts a crossfade towards source B. `xf_frames` = fade duration in
    /// frames, `start_at` = absolute position (frames pushed) where the fade
    /// starts — the mixer forwards A as-is until then. `gen_a`/`gen_b` =
    /// generations of A's and B's chunks. `xf_frames == 0` = simple switch.
    StartCrossfade {
        cons_b: Cons,
        xf_frames: usize,
        channels: usize,
        gen_a: u64,
        gen_b: u64,
        start_at: u64,
        /// The decoder of B pushed its last frame.
        b_ended: Arc<AtomicBool>,
    },
    /// Sent before a `StartCrossfade`, which the engine then follows like a
    /// `PlayNext`: the counter goes on, and the mixer waits for the frames of
    /// the current source until its decoder ended. Without it, what its ring
    /// holds is all that is left of it.
    Handover(Arc<Handover>),
    /// Gapless: this track starts at the frame that follows the last one of
    /// the current source. The counter goes on: `Handover` says where it starts.
    PlayNext {
        cons: Cons,
        channels: usize,
        handover: Arc<Handover>,
    },
    /// The track of the last `PlayNext` or `StartCrossfade` is not wanted any
    /// more, whether it waits or is already sent: back to the one before it.
    BackToCurrent,
    /// Cancels an ongoing crossfade: we switch back to source B alone.
    CancelCrossfade,
    /// Re-aligns the pushed-frames counter (after a seek, in source frames).
    SetCount(u64),
    Stop,
}

/// Track waiting for the end of the current source.
struct Next {
    cons: Cons,
    channels: usize,
    handover: Arc<Handover>,
}

/// Handle of the mixer thread.
pub struct MixerHandle {
    cmd_tx: mpsc::Sender<MixerCmd>,
    /// Commands sent, and commands whose effect shows in `frames_pushed`.
    sent: AtomicU64,
    applied: Arc<AtomicU64>,
    /// Frames of the current source pushed into the output ring.
    pub frames_pushed: Arc<AtomicU64>,
    /// True when everything has been pushed AND consumed by the callback (real
    /// end of playback): source empty, no fade ongoing, output ring
    /// empty. The engine uses it to defer `EndOfTrack`.
    pub drained: Arc<AtomicBool>,
    stop_flag: Arc<AtomicBool>,
    join: Option<JoinHandle<()>>,
}

impl MixerHandle {
    pub fn send(&self, cmd: MixerCmd) {
        self.sent.fetch_add(1, Ordering::SeqCst);
        let _ = self.cmd_tx.send(cmd);
    }

    /// Frames of the current track sent to the output. `None` while the counter
    /// is still the one of the previous track or of the place left by a jump:
    /// read too early, it made the engine skip a whole track (#1062, #1074).
    pub fn position(&self) -> Option<u64> {
        let sent = self.sent.load(Ordering::SeqCst);
        (self.applied.load(Ordering::SeqCst) >= sent)
            .then(|| self.frames_pushed.load(Ordering::SeqCst))
    }

    pub fn stop(mut self) {
        self.stop_flag.store(true, Ordering::SeqCst);
        let _ = self.cmd_tx.send(MixerCmd::Stop);
        if let Some(j) = self.join.take() {
            let _ = j.join();
        }
    }
}

/// Starts the mixer thread. Returns the handle and the consumer of the output
/// ring (to hand back to the audio callback via `WorkerMsg::Ready`).
/// `frames_out` = frames actually consumed by the callback: the mixer
/// paces itself on it (~2 s margin) so as not to buffer the whole track in
/// advance — otherwise the tail of track A would already have gone into the
/// output ring at crossfade time and the fade would be inaudible.
pub fn spawn_mixer(
    generation: Arc<AtomicU64>,
    ring_chunks: usize,
    frames_out: Arc<AtomicU64>,
) -> (MixerHandle, Cons) {
    let (cmd_tx, cmd_rx) = mpsc::channel();
    let (prod, cons) = make_ring(ring_chunks);
    let frames_pushed = Arc::new(AtomicU64::new(0));
    let fp = frames_pushed.clone();
    let g = generation.clone();
    let fo = frames_out;
    let stop_flag = Arc::new(AtomicBool::new(false));
    let sf = stop_flag.clone();
    let drained = Arc::new(AtomicBool::new(true));
    let dr = drained.clone();
    let applied = Arc::new(AtomicU64::new(0));
    let ap = applied.clone();
    let join = std::thread::Builder::new()
        .name("auris-mixer".into())
        .spawn(move || run(cmd_rx, prod, g, fp, fo, sf, dr, ap))
        .expect("spawn mixer");
    (
        MixerHandle {
            cmd_tx,
            sent: AtomicU64::new(0),
            applied,
            frames_pushed,
            drained,
            stop_flag,
            join: Some(join),
        },
        cons,
    )
}

/// Pushes a chunk into the output ring (with backpressure). Returns
/// false if a Stop arrives while waiting. NEVER consumes the command
/// channel (otherwise a command would be lost during the wait).
fn push_chunk(prod: &mut Prod, stop: &AtomicBool, mut chunk: Chunk) -> bool {
    loop {
        match prod.try_push(chunk) {
            Ok(()) => return true,
            Err(c) => {
                chunk = c;
                if stop.load(Ordering::SeqCst) {
                    return false;
                }
                std::thread::sleep(Duration::from_millis(2));
            }
        }
    }
}

#[allow(clippy::too_many_arguments)]
fn run(
    cmd_rx: mpsc::Receiver<MixerCmd>,
    mut prod: Prod,
    generation: Arc<AtomicU64>,
    frames: Arc<AtomicU64>,
    frames_out: Arc<AtomicU64>,
    stop: Arc<AtomicBool>,
    drained: Arc<AtomicBool>,
    applied: Arc<AtomicU64>,
) {
    let mut src: Option<Cons> = None;
    let mut src_channels = 1usize;
    let mut pace_margin: u64 = 2 * 48000;
    let mut xf: Option<Xf> = None;
    let mut next: Option<Next> = None;
    // for the `StartCrossfade` that follows
    let mut handover: Option<Arc<Handover>> = None;
    // source replaced by the last change of track, for `BackToCurrent`
    let mut before: Option<(Cons, usize)> = None;
    let mut received = 0u64;

    'outer: loop {
        // drains the pending commands
        loop {
            let cmd = cmd_rx.try_recv();
            received += u64::from(cmd.is_ok());
            match cmd {
                Ok(MixerCmd::SetSource {
                    cons,
                    channels,
                    rate,
                }) => {
                    src = Some(cons);
                    src_channels = channels.max(1);
                    pace_margin = 2 * rate.max(1) as u64;
                    xf = None;
                    next = None;
                    before = None;
                    frames.store(0, Ordering::SeqCst);
                }
                Ok(MixerCmd::Handover(h)) => handover = Some(h),
                Ok(MixerCmd::StartCrossfade {
                    cons_b,
                    xf_frames,
                    channels,
                    gen_a,
                    gen_b,
                    start_at,
                    b_ended,
                }) => {
                    // one still there was given up by the engine
                    next = None;
                    before = None;
                    if xf_frames == 0 || src.is_none() {
                        // gapless without fade: B becomes the source directly
                        src = Some(cons_b);
                        src_channels = channels.max(1);
                        xf = None;
                        frames.store(0, Ordering::SeqCst);
                    } else {
                        xf = Some(Xf {
                            cons_b,
                            xf_frames,
                            channels: channels.max(1),
                            done: 0,
                            gen_a,
                            gen_b,
                            start_at,
                            b_ended,
                            handover: handover.take(),
                            a: Vec::new(),
                            b: None,
                        });
                        tracing::debug!(
                            "mixer: StartCrossfade recu (frames={}, start_at={start_at}, xf_frames={xf_frames}, generation={})",
                            frames.load(Ordering::SeqCst),
                            generation.load(Ordering::SeqCst)
                        );
                    }
                }
                Ok(MixerCmd::PlayNext {
                    cons,
                    channels,
                    handover,
                }) => {
                    before = None;
                    next = Some(Next {
                        cons,
                        channels: channels.max(1),
                        handover,
                    });
                }
                Ok(MixerCmd::BackToCurrent) => {
                    // one that waits or fades in left the current source in place
                    if next.take().is_none()
                        && xf.take().is_none()
                        && let Some((cons, channels)) = before.take()
                    {
                        src = Some(cons);
                        src_channels = channels;
                    }
                }
                Ok(MixerCmd::CancelCrossfade) => {
                    if let Some(x) = xf.take() {
                        src = Some(x.cons_b);
                        src_channels = x.channels;
                    }
                }
                Ok(MixerCmd::SetCount(n)) => frames.store(n, Ordering::SeqCst),
                Ok(MixerCmd::Stop) | Err(mpsc::TryRecvError::Disconnected) => break 'outer,
                Err(mpsc::TryRecvError::Empty) => break,
            }
        }
        if let Some(x) = xf.take_if(|x| x.done >= x.xf_frames) {
            // fade finished: B becomes the main source
            before = src.replace(x.cons_b).map(|cons| (cons, src_channels));
            src_channels = x.channels;
            if x.handover.is_none() {
                // the counter restarts at the current position in B
                frames.store(x.xf_frames as u64, Ordering::SeqCst);
            }
            tracing::debug!(
                "mixer: fondu termine, B devient la source (frames={})",
                x.xf_frames
            );
        }
        // until a fade is over, the counter is the one of the track that ends
        applied.store(received - u64::from(xf.is_some()), Ordering::SeqCst);

        // Real end of playback: nothing left to push (source empty, no
        // fade) and the output ring is empty (all consumed
        // by the callback). Set back to false at each push below.
        let is_drained = xf.is_none()
            && next.is_none()
            && prod.is_empty()
            && src.as_ref().map(|c| c.is_empty()).unwrap_or(true);
        drained.store(is_drained, Ordering::SeqCst);

        // Real-time pacing: we do not push more than `pace_margin`
        // frames beyond what the callback has already consumed, to
        // keep the end of the track available in the source ring (the
        // crossfade mixes it with the start of the next track).
        let ahead = frames
            .load(Ordering::SeqCst)
            .saturating_sub(frames_out.load(Ordering::SeqCst));
        if ahead >= pace_margin {
            std::thread::sleep(Duration::from_millis(2));
            continue;
        }

        if let Some(x) = xf.as_mut() {
            // --- mode crossfade ---
            // Before start_at, we forward A as-is (B is only pre-decoded).
            if !x.started() && frames.load(Ordering::SeqCst) < x.start_at {
                if let Some(cons) = src.as_mut() {
                    // read before the ring, like every end of track below
                    let a_over = x.a_ended() || !cons.write_is_held();
                    match cons.try_pop() {
                        Some(chunk)
                            if chunk.generation == x.gen_a
                                || chunk.generation == generation.load(Ordering::SeqCst) =>
                        {
                            let fr = chunk.data.frames(x.channels) as u64;
                            frames.fetch_add(fr, Ordering::SeqCst);
                            // not the generation read now: a jump may just have
                            // changed it, and this comes from before
                            let chunk = Chunk {
                                generation: x.gen_b,
                                data: chunk.data,
                            };
                            if !push_chunk(&mut prod, &stop, chunk) {
                                break 'outer;
                            }
                        }
                        Some(_) => {} // stale generation: dropped
                        // A is shorter than announced: B starts now
                        None if a_over => x.start_at = 0,
                        None => std::thread::sleep(Duration::from_millis(1)),
                    }
                } else {
                    std::thread::sleep(Duration::from_millis(1));
                }
                continue;
            }
            // A chunk of B is needed to move forward (A stays buffered otherwise).
            if x.b.is_none() {
                let b_over = x.b_ended.load(Ordering::SeqCst) || !x.cons_b.write_is_held();
                match x.cons_b.try_pop() {
                    Some(Chunk {
                        generation: cg,
                        data: ChunkData::F32(v),
                    }) if cg == x.gen_b || cg == generation.load(Ordering::SeqCst) => {
                        x.b = Some(v);
                    }
                    Some(Chunk {
                        data: ChunkData::I24Dop(_),
                        ..
                    }) => {
                        // unexpected (the engine only starts a fade on PCM):
                        // we drop the fade and B becomes the source
                        let x = xf.take().unwrap();
                        src = Some(x.cons_b);
                        src_channels = x.channels;
                        continue;
                    }
                    Some(_) => continue, // stale generation: dropped
                    // B is shorter than the fade: it ends here
                    None if b_over => {
                        if x.start(frames.load(Ordering::SeqCst)) {
                            x.xf_frames = x.done;
                        }
                        continue;
                    }
                    None => {
                        std::thread::sleep(Duration::from_millis(1));
                        continue;
                    }
                }
            }
            if !x.start(frames.load(Ordering::SeqCst)) {
                std::thread::sleep(Duration::from_millis(1));
                continue; // given up: `BackToCurrent` is on its way
            }
            // as many frames of A, whatever the size of its chunks
            while x.wants_a() {
                let a_over = x.a_ended()
                    || x.handover.is_none()
                    || src.as_ref().is_none_or(|cons| !cons.write_is_held());
                match src.as_mut().and_then(|cons| cons.try_pop()) {
                    Some(Chunk {
                        generation: cg,
                        data: ChunkData::F32(v),
                    }) if cg == x.gen_a => x.a.extend(v),
                    Some(_) => {} // dropped
                    None if a_over => break,
                    None => {
                        std::thread::sleep(Duration::from_millis(1));
                        continue 'outer;
                    }
                }
            }
            let out = x.mix();
            let pushed_frames = (out.len() / x.channels) as u64;
            frames.fetch_add(pushed_frames, Ordering::SeqCst);
            let generation = x.gen_b;
            if !push_chunk(
                &mut prod,
                &stop,
                Chunk {
                    generation,
                    data: ChunkData::F32(out),
                },
            ) {
                break 'outer;
            }
        } else if let Some(cons) = src.as_mut() {
            // --- normal mode: forward ---
            // Read before the ring: a decoder that ended pushes nothing more. One
            // that failed ended too, or left its side of the ring.
            let over = next
                .as_ref()
                .is_some_and(|n| n.handover.current_ended() || !cons.write_is_held());
            match cons.try_pop() {
                Some(chunk) => {
                    let g = generation.load(Ordering::SeqCst);
                    if chunk.generation == g {
                        let fr = chunk.data.frames(src_channels) as u64;
                        frames.fetch_add(fr, Ordering::SeqCst);
                        if !push_chunk(&mut prod, &stop, chunk) {
                            break 'outer;
                        }
                    }
                    // otherwise: stale generation (seek / track change) -> dropped
                }
                None if over => {
                    if let Some(n) = next.take()
                        && n.handover.take(frames.load(Ordering::SeqCst))
                    {
                        before = src.replace(n.cons).map(|cons| (cons, src_channels));
                        src_channels = n.channels;
                    }
                }
                None => std::thread::sleep(Duration::from_millis(1)),
            }
        } else {
            std::thread::sleep(Duration::from_millis(1));
        }
    }
}

#[cfg(test)]
#[path = "mixer_tests.rs"]
mod tests;

#[cfg(test)]
#[path = "mixer/fade_tests.rs"]
mod fade_tests;
