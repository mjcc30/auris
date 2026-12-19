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
//! - [`MixerHandle::frames_pushed`] counts the frames of the current source
//!   pushed into the output ring: this is the "source position" used
//!   by the engine to trigger the preload at `duration - crossfade`.

use std::f64::consts::FRAC_PI_2;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, mpsc};
use std::thread::JoinHandle;
use std::time::Duration;

use ringbuf::traits::{Consumer, Observer, Producer};

use crate::decoder::{Chunk, ChunkData};
use crate::output::{Cons, Prod, make_ring};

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
    },
    /// Cancels an ongoing crossfade: we switch back to source B alone.
    CancelCrossfade,
    /// Re-aligns the pushed-frames counter (after a seek, in source frames).
    SetCount(u64),
    Stop,
}

struct Xf {
    cons_b: Cons,
    xf_frames: usize,
    channels: usize,
    done: usize,
    gen_a: u64,
    gen_b: u64,
    /// Position (frames pushed) from which the fade starts.
    start_at: u64,
}

/// Handle of the mixer thread.
pub struct MixerHandle {
    pub cmd_tx: mpsc::Sender<MixerCmd>,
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
    let join = std::thread::Builder::new()
        .name("auris-mixer".into())
        .spawn(move || run(cmd_rx, prod, g, fp, fo, sf, dr))
        .expect("spawn mixer");
    (
        MixerHandle {
            cmd_tx,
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

fn run(
    cmd_rx: mpsc::Receiver<MixerCmd>,
    mut prod: Prod,
    generation: Arc<AtomicU64>,
    frames: Arc<AtomicU64>,
    frames_out: Arc<AtomicU64>,
    stop: Arc<AtomicBool>,
    drained: Arc<AtomicBool>,
) {
    let mut src: Option<Cons> = None;
    let mut src_channels = 1usize;
    let mut pace_margin: u64 = 2 * 48000;
    let mut xf: Option<Xf> = None;
    // partially consumed F32 stash: (interleaved samples, offset)
    let mut stash_a: Option<(Vec<f32>, usize)> = None;
    let mut stash_b: Option<(Vec<f32>, usize)> = None;

    'outer: loop {
        // drains the pending commands
        loop {
            match cmd_rx.try_recv() {
                Ok(MixerCmd::SetSource {
                    cons,
                    channels,
                    rate,
                }) => {
                    src = Some(cons);
                    src_channels = channels.max(1);
                    pace_margin = 2 * rate.max(1) as u64;
                    xf = None;
                    stash_a = None;
                    stash_b = None;
                    frames.store(0, Ordering::SeqCst);
                }
                Ok(MixerCmd::StartCrossfade {
                    cons_b,
                    xf_frames,
                    channels,
                    gen_a,
                    gen_b,
                    start_at,
                }) => {
                    if xf_frames == 0 || src.is_none() {
                        // gapless without fade: B becomes the source directly
                        src = Some(cons_b);
                        src_channels = channels.max(1);
                        xf = None;
                        stash_a = None;
                        stash_b = None;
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
                        });
                        stash_b = None;
                        tracing::debug!(
                            "mixer: StartCrossfade recu (frames={}, start_at={start_at}, xf_frames={xf_frames}, generation={})",
                            frames.load(Ordering::SeqCst),
                            generation.load(Ordering::SeqCst)
                        );
                    }
                }
                Ok(MixerCmd::CancelCrossfade) => {
                    if let Some(x) = xf.take() {
                        src = Some(x.cons_b);
                        src_channels = x.channels;
                        stash_a = None;
                        stash_b = None;
                    }
                }
                Ok(MixerCmd::SetCount(n)) => frames.store(n, Ordering::SeqCst),
                Ok(MixerCmd::Stop) | Err(mpsc::TryRecvError::Disconnected) => break 'outer,
                Err(mpsc::TryRecvError::Empty) => break,
            }
        }

        // Real end of playback: nothing left to push (source empty, no
        // fade, no stash) and the output ring is empty (all consumed
        // by the callback). Set back to false at each push below.
        let is_drained = xf.is_none()
            && stash_a.is_none()
            && stash_b.is_none()
            && prod.is_empty()
            && src.as_ref().map(|c| c.is_empty()).unwrap_or(true);
        drained.store(is_drained, Ordering::SeqCst);

        if let Some(x) = xf.as_mut() {
            // --- mode crossfade ---
            // Before start_at, we forward A as-is (B is only pre-decoded).
            if frames.load(Ordering::SeqCst) < x.start_at {
                if let Some(cons) = src.as_mut() {
                    match cons.try_pop() {
                        Some(chunk)
                            if chunk.generation == x.gen_a
                                || chunk.generation == generation.load(Ordering::SeqCst) =>
                        {
                            let fr = chunk.data.frames(x.channels) as u64;
                            frames.fetch_add(fr, Ordering::SeqCst);
                            // re-tagged with the current generation (bump at the fade)
                            let gnow = generation.load(Ordering::SeqCst);
                            let chunk = Chunk {
                                generation: gnow,
                                data: chunk.data,
                            };
                            if !push_chunk(&mut prod, &stop, chunk) {
                                break 'outer;
                            }
                        }
                        Some(_) => {} // stale generation: dropped
                        None => std::thread::sleep(Duration::from_millis(1)),
                    }
                } else {
                    std::thread::sleep(Duration::from_millis(1));
                }
                continue;
            }
            // A chunk of B is needed to move forward (A stays buffered otherwise).
            if stash_b.is_none() {
                match x.cons_b.try_pop() {
                    Some(Chunk {
                        generation: cg,
                        data: ChunkData::F32(v),
                    }) if cg == x.gen_b || cg == generation.load(Ordering::SeqCst) => {
                        stash_b = Some((v, 0));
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
                        stash_a = None;
                        continue;
                    }
                    Some(_) => {} // stale generation: dropped
                    None => {
                        std::thread::sleep(Duration::from_millis(1));
                        continue;
                    }
                }
            }
            // A remaining (optional)
            if stash_a.is_none()
                && let Some(cons) = src.as_mut()
            {
                match cons.try_pop() {
                    Some(Chunk {
                        generation: cg,
                        data: ChunkData::F32(v),
                    }) if cg == x.gen_a => stash_a = Some((v, 0)),
                    Some(_) => {} // dropped
                    None => {}
                }
            }
            // mixes the whole chunk B with the equal-power curve
            let channels = x.channels;
            let (bv, boff) = stash_b.as_mut().unwrap();
            let n = bv.len();
            let mut out = Vec::with_capacity(n);
            let mut i = *boff;
            while i < n {
                let t = (x.done as f64 / x.xf_frames as f64).min(1.0);
                let wa = (t * FRAC_PI_2).cos() as f32;
                let wb = (t * FRAC_PI_2).sin() as f32;
                let b = bv[i];
                let a = match stash_a.as_mut() {
                    Some((av, ao)) if *ao < av.len() => {
                        let v = av[*ao];
                        *ao += 1;
                        Some(v)
                    }
                    _ => None,
                };
                // if A runs out mid-fade, B goes to full power
                out.push(match a {
                    Some(av) => av * wa + b * wb,
                    None => b,
                });
                i += 1;
                if i % channels == 0 {
                    x.done += 1;
                }
            }
            *boff = n;
            stash_b = None;
            // stash_a fully consumed -> we set it back to None so that the
            // next round re-pops one from source A (otherwise A would
            // only contribute on its first chunk).
            if matches!(&stash_a, Some((av, ao)) if *ao >= av.len()) {
                stash_a = None;
            }
            let pushed_frames = (n / channels) as u64;
            frames.fetch_add(pushed_frames, Ordering::SeqCst);
            let gnow = generation.load(Ordering::SeqCst);
            if !push_chunk(
                &mut prod,
                &stop,
                Chunk {
                    generation: gnow,
                    data: ChunkData::F32(out),
                },
            ) {
                break 'outer;
            }
            if x.done >= x.xf_frames {
                // fade finished: B becomes the main source, the counter
                // restarts at the current position in B (the xf_frames mixed)
                let x = xf.take().unwrap();
                src = Some(x.cons_b);
                src_channels = x.channels;
                stash_a = None;
                frames.store(x.xf_frames as u64, Ordering::SeqCst);
                tracing::debug!(
                    "mixer: fondu termine, B devient la source (frames={})",
                    x.xf_frames
                );
            }
        } else if let Some(cons) = src.as_mut() {
            // --- normal mode: forward ---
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
                None => std::thread::sleep(Duration::from_millis(1)),
            }
        } else {
            std::thread::sleep(Duration::from_millis(1));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::output::make_ring;
    use ringbuf::traits::Consumer;

    fn f32_chunk(generation: u64, v: Vec<f32>) -> Chunk {
        Chunk {
            generation,
            data: ChunkData::F32(v),
        }
    }

    fn pop_f32(cons: &mut Cons) -> (u64, Vec<f32>) {
        for _ in 0..200 {
            if let Some(Chunk {
                generation,
                data: ChunkData::F32(v),
            }) = cons.try_pop()
            {
                return (generation, v);
            }
            std::thread::sleep(Duration::from_millis(10));
        }
        panic!("aucun chunk reçu sur l'anneau de sortie");
    }

    #[test]
    fn crossfade_mix_equal_power_puis_b_seul() {
        let generation = Arc::new(AtomicU64::new(1));
        let (handle, mut cons_out) =
            spawn_mixer(generation.clone(), 16, Arc::new(AtomicU64::new(0)));
        let (mut prod_a, cons_a) = make_ring(16);
        let (mut prod_b, cons_b) = make_ring(16);

        handle
            .cmd_tx
            .send(MixerCmd::SetSource {
                cons: cons_a,
                channels: 1,
                rate: 44100,
            })
            .unwrap();
        // the engine bumps the generation at fade start
        generation.store(2, Ordering::SeqCst);
        handle
            .cmd_tx
            .send(MixerCmd::StartCrossfade {
                cons_b,
                xf_frames: 4,
                channels: 1,
                gen_a: 1,
                gen_b: 2,
                start_at: 0,
            })
            .unwrap();
        prod_a.try_push(f32_chunk(1, vec![0.5; 8])).unwrap();
        prod_b.try_push(f32_chunk(2, vec![-0.5; 8])).unwrap();

        let (g, v) = pop_f32(&mut cons_out);
        assert_eq!(g, 2);
        assert_eq!(v.len(), 8);
        let wa = |t: f64| (t * FRAC_PI_2).cos() as f32;
        let wb = |t: f64| (t * FRAC_PI_2).sin() as f32;
        for (i, s) in v.iter().enumerate() {
            let t = (i as f64 / 4.0).min(1.0);
            let expected = 0.5 * wa(t) + (-0.5) * wb(t);
            assert!(
                (*s - expected).abs() < 1e-6,
                "frame {i}: attendu {expected}, reçu {s}",
            );
        }
        // the fade is finished (done=8 >= xf_frames=4): B alone, counter = xf_frames
        assert_eq!(handle.frames_pushed.load(Ordering::SeqCst), 4);
        handle.stop();
    }

    #[test]
    fn normal_forward_et_purge_generation_perimee() {
        let generation = Arc::new(AtomicU64::new(1));
        let (handle, mut cons_out) =
            spawn_mixer(generation.clone(), 16, Arc::new(AtomicU64::new(0)));
        let (mut prod_a, cons_a) = make_ring(16);
        handle
            .cmd_tx
            .send(MixerCmd::SetSource {
                cons: cons_a,
                channels: 2,
                rate: 44100,
            })
            .unwrap();

        prod_a.try_push(f32_chunk(1, vec![0.1; 4])).unwrap(); // 2 stereo frames, current generation
        let (g, v) = pop_f32(&mut cons_out);
        assert_eq!(g, 1);
        assert_eq!(v, vec![0.1; 4]);
        assert_eq!(handle.frames_pushed.load(Ordering::SeqCst), 2);

        // seek: the engine bumps the generation -> the old chunks are dropped
        generation.store(2, Ordering::SeqCst);
        prod_a.try_push(f32_chunk(1, vec![9.0; 4])).unwrap(); // stale
        prod_a.try_push(f32_chunk(2, vec![0.2; 4])).unwrap(); // new
        let (g, v) = pop_f32(&mut cons_out);
        assert_eq!(g, 2);
        assert_eq!(v, vec![0.2; 4]);
        assert_eq!(handle.frames_pushed.load(Ordering::SeqCst), 4);
        handle.stop();
    }

    #[test]
    fn set_count_recale_le_compteur() {
        let generation = Arc::new(AtomicU64::new(1));
        let (handle, _cons_out) = spawn_mixer(generation, 8, Arc::new(AtomicU64::new(0)));
        handle.cmd_tx.send(MixerCmd::SetCount(44100 * 30)).unwrap();
        // The mixer thread applies commands asynchronously: wait for the
        // counter with a deadline instead of a fixed wall-clock sleep, which
        // flaked when the thread was descheduled under CI load (#812).
        let deadline = std::time::Instant::now() + Duration::from_secs(5);
        while handle.frames_pushed.load(Ordering::SeqCst) != 44100 * 30 {
            assert!(
                std::time::Instant::now() < deadline,
                "SetCount never applied by the mixer thread"
            );
            std::thread::sleep(Duration::from_millis(1));
        }
        handle.stop();
    }

    #[test]
    fn cancel_crossfade_repasse_sur_b_sans_mixer() {
        let generation = Arc::new(AtomicU64::new(1));
        let (handle, mut cons_out) =
            spawn_mixer(generation.clone(), 16, Arc::new(AtomicU64::new(0)));
        let (_prod_a, cons_a) = make_ring(16);
        let (mut prod_b, cons_b) = make_ring(16);
        handle
            .cmd_tx
            .send(MixerCmd::SetSource {
                cons: cons_a,
                channels: 1,
                rate: 44100,
            })
            .unwrap();
        generation.store(2, Ordering::SeqCst);
        handle
            .cmd_tx
            .send(MixerCmd::StartCrossfade {
                cons_b,
                xf_frames: 100,
                channels: 1,
                gen_a: 1,
                gen_b: 2,
                start_at: 0,
            })
            .unwrap();
        handle.cmd_tx.send(MixerCmd::CancelCrossfade).unwrap();
        prod_b.try_push(f32_chunk(2, vec![0.7; 4])).unwrap();
        let (g, v) = pop_f32(&mut cons_out);
        assert_eq!(g, 2);
        assert_eq!(v, vec![0.7; 4]); // B as-is, no fade
        handle.stop();
    }

    #[test]
    fn crossfade_attend_start_at_avant_de_mixer() {
        let generation = Arc::new(AtomicU64::new(1));
        let (handle, mut cons_out) =
            spawn_mixer(generation.clone(), 16, Arc::new(AtomicU64::new(0)));
        let (mut prod_a, cons_a) = make_ring(16);
        let (mut prod_b, cons_b) = make_ring(16);
        handle
            .cmd_tx
            .send(MixerCmd::SetSource {
                cons: cons_a,
                channels: 1,
                rate: 44100,
            })
            .unwrap();
        generation.store(2, Ordering::SeqCst);
        // fade of 4 frames starting at frame 8: A first forwarded pure
        handle
            .cmd_tx
            .send(MixerCmd::StartCrossfade {
                cons_b,
                xf_frames: 4,
                channels: 1,
                gen_a: 1,
                gen_b: 2,
                start_at: 8,
            })
            .unwrap();
        prod_a.try_push(f32_chunk(1, vec![0.5; 8])).unwrap();
        prod_b.try_push(f32_chunk(2, vec![-0.5; 8])).unwrap();

        let (g, v) = pop_f32(&mut cons_out);
        assert_eq!(g, 2); // re-tagged current generation
        assert_eq!(v, vec![0.5; 8]); // A as-is before start_at
        let (g, v) = pop_f32(&mut cons_out);
        assert_eq!(g, 2);
        assert_eq!(v.len(), 8); // then the mix
        handle.stop();
    }

    #[test]
    fn start_crossfade_sans_source_branche_b_direct() {
        let generation = Arc::new(AtomicU64::new(5));
        let (handle, mut cons_out) =
            spawn_mixer(generation.clone(), 16, Arc::new(AtomicU64::new(0)));
        let (mut prod_b, cons_b) = make_ring(16);
        handle
            .cmd_tx
            .send(MixerCmd::StartCrossfade {
                cons_b,
                xf_frames: 10,
                channels: 1,
                gen_a: 4,
                gen_b: 5,
                start_at: 0,
            })
            .unwrap();
        prod_b.try_push(f32_chunk(5, vec![0.3; 2])).unwrap();
        let (g, v) = pop_f32(&mut cons_out);
        assert_eq!(g, 5);
        assert_eq!(v, vec![0.3; 2]);
        handle.stop();
    }
}
