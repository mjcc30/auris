//! Per-track decode worker: opens the URI, decodes into the ring and
//! reports to the engine (`WorkerMsg`).

mod opening;
#[cfg(test)]
mod ready_tests;
mod ring;
#[cfg(test)]
mod tests;
mod until_end;

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, mpsc};
use std::thread::JoinHandle;
use std::time::Duration;

use auris_core::AurisError;
use auris_sources::SourcesManager;
use ringbuf::traits::Observer;

use crate::decoder::{Chunk, Decoder, OutputSpec, TrackMeta, open_decoder_with_path};
use crate::output::{Cons, Prod, make_ring};

use super::{CHUNK_FRAMES, RING_CHUNKS};

pub(in crate::engine) use opening::Opening;
pub(in crate::engine) use ring::*;
use until_end::UntilEnd;

pub(in crate::engine) enum WorkerCmd {
    /// Position in seconds, and generation of the chunks decoded from there.
    Seek(f64, u64),
    /// Loudness normalization gain applied to PCM samples (1.0 = neutral).
    SetGain(f32),
    /// Automix (#121): holds the decoded chunks until the BPM then the
    /// tempo_ratio sent by the engine (nothing is pushed to the ring before that).
    SetAutomix,
    /// Automix (#121): tempo-stretch applied to the whole stream B (1.0 = none).
    /// Before the BPM is told, the fade cannot wait for it: ends the hold, without
    /// stretch (#1082).
    SetTempoRatio(f64),
    Stop,
}

/// Messages from the decode worker to the engine.
pub enum WorkerMsg {
    Ready {
        spec: OutputSpec,
        meta: Box<TrackMeta>,
        duration: Option<f64>,
        cons: Cons,
    },
    Seeked(f64),
    /// Estimated BPM of the track start (on-board analysis, automix #121);
    /// sent once, ~ANALYSIS_SECS after decoding started.
    Bpm(Option<f64>),
    EndOfTrack,
    Error(String),
}

pub(in crate::engine) struct WorkerHandle {
    pub(in crate::engine) msg_rx: mpsc::Receiver<WorkerMsg>,
    pub(in crate::engine) cmd_tx: mpsc::Sender<WorkerCmd>,
    pub(in crate::engine) join: Option<JoinHandle<()>>,
    /// The last frame is in the ring, or the decoder failed: nothing more comes
    /// until a seek.
    pub(in crate::engine) ended: Arc<AtomicBool>,
    pub(in crate::engine) opening: Arc<Opening>,
}

/// Next track preloaded (crossfade / gapless), waiting for promotion.
pub(in crate::engine) struct PendingNext {
    pub(in crate::engine) worker: WorkerHandle,
    pub(in crate::engine) index: usize,
    pub(in crate::engine) uri: String,
    /// Automix (#121): `Ready` payload set aside while waiting for B's BPM.
    pub(in crate::engine) ready: Option<Box<PendingReady>>,
    /// Gapless (#1074): given to the mixer, not heard yet.
    pub(in crate::engine) queued: Option<super::gapless::Queued>,
}

/// `WorkerMsg::Ready` payload of a preloaded track, waiting for promotion.
pub(in crate::engine) struct PendingReady {
    pub(in crate::engine) spec: OutputSpec,
    pub(in crate::engine) meta: Box<TrackMeta>,
    pub(in crate::engine) duration: Option<f64>,
    pub(in crate::engine) cons: Cons,
}

/// Max time `WorkerHandle::stop` waits for the worker to exit before
/// detaching it (#770): a worker blocked in a long I/O read (network
/// stream, slow disk) must not freeze the engine thread in `join()`
/// indefinitely — no command would be processed and no error surfaced. One that
/// decodes, or reads a sound card, answers well before.
pub(in crate::engine) const STOP_JOIN_TIMEOUT: Duration = Duration::from_millis(300);

impl WorkerHandle {
    /// Stops the decoder without waiting for it: in the middle of a slow
    /// download, it would hold a jump for seconds.
    pub(in crate::engine) fn leave(self) {
        let _ = self.cmd_tx.send(WorkerCmd::Stop);
        self.opening.give_up();
    }

    pub(in crate::engine) fn stop(mut self) {
        let _ = self.cmd_tx.send(WorkerCmd::Stop);
        self.opening.give_up();
        if let Some(j) = self.join.take() {
            let limit = self.opening.stop_limit();
            let deadline = std::time::Instant::now() + limit;
            loop {
                if j.is_finished() {
                    let _ = j.join();
                    return;
                }
                if std::time::Instant::now() >= deadline {
                    // Detach: dropping the `JoinHandle` lets the thread run
                    // to completion. The worker sees `Stop` at its next
                    // command check (top of the decode loop, `push_blocking`,
                    // `wait_tempo_ratio`) and exits on its own; the engine
                    // must not wait for a blocked I/O read (#770).
                    tracing::warn!("worker did not exit within {limit:?}: detached (blocked I/O?)");
                    return;
                }
                std::thread::sleep(Duration::from_millis(10));
            }
        }
    }
}

/// Starts the decode worker for a track. The chunks pushed by the worker
/// carry `generation`, then the one of each seek it applied: a seek that
/// bumps the generation purges every chunk decoded before it.
///
/// The worker lives until `Stop`, past its last frame: a jump back is still
/// possible while the end of the track is heard (#1074).
pub(in crate::engine) fn spawn_worker(
    sources: Arc<SourcesManager>,
    uri: String,
    mut generation: u64,
    prefetch: bool,
    dsd_pcm: bool,
) -> WorkerHandle {
    let (msg_tx, msg_rx) = mpsc::channel();
    let (cmd_tx, cmd_rx) = mpsc::channel();
    let ended = Arc::new(AtomicBool::new(false));
    let ended_flag = ended.clone();
    let opening = Arc::<Opening>::default();
    let opening_here = opening.clone();
    let handle = std::thread::spawn(move || {
        let (ended, opening) = (ended_flag, opening_here);
        let rt = match tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
        {
            Ok(r) => r,
            Err(e) => {
                let _ = msg_tx.send(WorkerMsg::Error(format!("runtime: {e}")));
                return;
            }
        };
        let open = |prefetch: bool| -> Result<Box<dyn Decoder>, String> {
            let link = auris_core::public_link(&uri);
            let reader = rt
                .block_on(opening.run(async {
                    if prefetch {
                        sources.open_uri_prefetch(&uri).await
                    } else {
                        sources.open_uri(&uri).await
                    }
                }))
                .map_err(|e| format!("ouverture {link}: {e}"))?;
            let ext = uri
                .rsplit('.')
                .next()
                .unwrap_or("")
                .split(['?', '#'])
                .next()
                .unwrap_or("");
            // Local path if the source is a local/USB mount: the ffmpeg fallback
            // then seeks natively in the container instead of re-decoding (#54).
            let local_path = sources.local_path_for_uri(&uri);
            let decoder = open_decoder_with_path(reader, ext, TrackMeta::default(), local_path)
                .map_err(|e| format!("decode {link}: {e}"))?;
            if dsd_pcm && decoder.spec().is_dsd_dop {
                return Ok(Box::new(crate::dsd_pcm::DsdPcmDecoder::new(decoder)));
            }
            Ok(decoder)
        };
        let decoder = match open(prefetch) {
            Ok(d) => d,
            Err(e) => {
                let _ = msg_tx.send(WorkerMsg::Error(e));
                return;
            }
        };
        opening.done();
        let spec = decoder.spec();
        let (mut prod, cons): (Prod, Cons) = make_ring(RING_CHUNKS);
        let mut ready = ReadyGate {
            msg_tx: msg_tx.clone(),
            spec,
            duration: decoder.duration_secs(),
            preroll_frames: preroll_frames(prefetch, sources.should_preroll(&uri), spec.rate),
            pending: Some((Box::new(decoder.meta().clone()), cons)),
        };
        if !ready.poll(0, false) {
            return;
        }
        let mut decoder = UntilEnd::new(decoder, || open(false).map_err(AurisError::other));
        let mut pushed_frames = 0usize;
        let mut gain: f32 = 1.0;
        // Automix (#121): on-board BPM detection + tempo-stretch of the stream.
        let mut automix = false;
        let mut bpm_buf: Vec<f32> = Vec::new();
        let bpm_target = (spec.rate as f64 * crate::automix::ANALYSIS_SECS) as usize;
        let mut bpm_sent = false;
        let mut hold: Vec<Chunk> = Vec::new();
        let mut stretch: Option<crate::automix::WsolaStream> = None;
        // Applies a command (a macro: it borrows most of the state of the loop).
        macro_rules! apply {
            ($cmd:expr) => {{
                let cmd = $cmd;
                if matches!(cmd, WorkerCmd::Seek(..)) {
                    hold.clear(); // decoded before the jump
                    if let Some(st) = stretch.as_mut() {
                        st.reset(); // so is what it holds (#1080)
                    }
                }
                if !apply_cmd(
                    cmd,
                    &mut decoder,
                    &msg_tx,
                    &mut gain,
                    &mut automix,
                    &mut generation,
                ) {
                    return;
                }
            }};
        }
        loop {
            match cmd_rx.try_recv() {
                Ok(cmd) => apply!(cmd),
                Err(mpsc::TryRecvError::Disconnected) => return,
                Err(mpsc::TryRecvError::Empty) => {}
            }
            let here = generation;
            let mut told = false; // the engine knows that the track is over
            match decoder.next_chunk(CHUNK_FRAMES) {
                Ok(Some(mut data)) => {
                    let mut carried = None;
                    // mono accumulation for BPM estimation (single send)
                    if !bpm_sent {
                        if let crate::decoder::ChunkData::F32(v) = &data {
                            let ch = spec.channels.max(1) as usize;
                            for f in v.chunks(ch) {
                                bpm_buf.push(f.iter().sum::<f32>() / ch as f32);
                            }
                        }
                        if bpm_buf.len() >= bpm_target {
                            let bpm = crate::automix::estimate_bpm(&bpm_buf, spec.rate);
                            let _ = msg_tx.send(WorkerMsg::Bpm(bpm));
                            bpm_sent = true;
                            if automix {
                                // We block the ring until the engine has
                                // sent back the tempo_ratio: all of B will be stretched.
                                match wait_tempo_ratio(
                                    &cmd_rx,
                                    Duration::from_secs(5),
                                    &mut carried,
                                ) {
                                    Ok(Some(r)) => {
                                        if (r - 1.0).abs() > 1e-9 {
                                            stretch = Some(crate::automix::WsolaStream::new(
                                                r,
                                                spec.channels as usize,
                                            ));
                                        }
                                    }
                                    Ok(None) => {}
                                    Err(()) => return,
                                }
                            }
                        }
                    }
                    let holds = automix && !bpm_sent;
                    if !holds {
                        // the tempo is known, or the fade could not wait for it
                        if !flush_hold(
                            &mut hold,
                            &mut stretch,
                            &mut prod,
                            &cmd_rx,
                            generation,
                            &mut carried,
                            &mut ready,
                        ) {
                            return;
                        }
                        if let Some(c) = carried {
                            apply!(c);
                        }
                        if generation != here {
                            continue; // `data` comes from before the jump (#1117)
                        }
                    }
                    pushed_frames += data.frames(spec.channels as usize);
                    if gain != 1.0
                        && let crate::decoder::ChunkData::F32(v) = &mut data
                    {
                        for s in v.iter_mut() {
                            *s *= gain;
                        }
                    }
                    if holds {
                        // nothing is pushed before the BPM + tempo_ratio
                        hold.push(Chunk { generation, data });
                        continue;
                    }
                    let chunk = match (stretch.as_mut(), data) {
                        (Some(st), crate::decoder::ChunkData::F32(v)) => {
                            st.push(&v);
                            let out = st.pull(v.len());
                            if out.is_empty() {
                                continue;
                            }
                            Chunk {
                                generation: here,
                                data: crate::decoder::ChunkData::F32(out),
                            }
                        }
                        (_, data) => Chunk {
                            generation: here,
                            data,
                        },
                    };
                    let mut carried = None;
                    if !ready.before_push(&prod)
                        || !push_blocking(&mut prod, chunk, &cmd_rx, &mut carried)
                    {
                        return;
                    }
                    if !ready.poll(pushed_frames, false) {
                        return;
                    }
                    if let Some(c) = carried {
                        apply!(c);
                    }
                    continue;
                }
                Ok(None) => {
                    let mut carried = None;
                    // track shorter than the analysis window: we still send
                    // the BPM (None if insufficient) to unblock
                    // the waiting engine (automix #121)
                    if !bpm_sent {
                        let bpm = crate::automix::estimate_bpm(&bpm_buf, spec.rate);
                        let _ = msg_tx.send(WorkerMsg::Bpm(bpm));
                        bpm_sent = true; // nothing to hold after a jump
                        if automix {
                            match wait_tempo_ratio(&cmd_rx, Duration::from_secs(2), &mut carried) {
                                Ok(Some(r)) => {
                                    if (r - 1.0).abs() > 1e-9 {
                                        stretch = Some(crate::automix::WsolaStream::new(
                                            r,
                                            spec.channels as usize,
                                        ));
                                    }
                                }
                                Ok(None) => {}
                                Err(()) => return,
                            }
                        }
                    }
                    if !flush_hold(
                        &mut hold,
                        &mut stretch,
                        &mut prod,
                        &cmd_rx,
                        generation,
                        &mut carried,
                        &mut ready,
                    ) {
                        return;
                    }
                    if let Some(c) = carried {
                        apply!(c);
                    }
                    // drains the stretcher to flush the OLA queue (a jump
                    // empties it and ends the loop)
                    if let Some(st) = stretch.as_mut() {
                        st.finish();
                    }
                    while let Some(out) = stretch
                        .as_mut()
                        .map(|st| st.pull(CHUNK_FRAMES * 4))
                        .filter(|out| !out.is_empty())
                    {
                        let mut carried = None;
                        if !ready.before_push(&prod)
                            || !push_blocking(
                                &mut prod,
                                Chunk {
                                    generation,
                                    data: crate::decoder::ChunkData::F32(out),
                                },
                                &cmd_rx,
                                &mut carried,
                            )
                        {
                            return;
                        }
                        if let Some(c) = carried {
                            apply!(c);
                        }
                    }
                    if !ready.poll(pushed_frames, true) {
                        return;
                    }
                    tracing::debug!("worker: EOF decode apres {pushed_frames} trames");
                }
                Err(e) => {
                    // the fade may have begun without the analysis: what is held
                    // is all the sound this track will ever give (#1150)
                    let mut carried = None;
                    if !flush_hold(
                        &mut hold,
                        &mut stretch,
                        &mut prod,
                        &cmd_rx,
                        generation,
                        &mut carried,
                        &mut ready,
                    ) {
                        return;
                    }
                    if let Some(c) = carried {
                        apply!(c);
                    }
                    if generation != here {
                        continue; // the failure comes from before the jump
                    }
                    ended.store(true, Ordering::SeqCst);
                    let _ = msg_tx.send(WorkerMsg::Error(e.to_string()));
                    told = true;
                }
            }
            // Over, unless a seek came while the last chunks were pushed. We wait
            // for the ring to be empty before signaling EndOfTrack, otherwise the
            // engine would stop playback while sound is still buffered; then for
            // a jump back.
            while generation == here {
                ended.store(true, Ordering::SeqCst);
                let cmd = if told {
                    cmd_rx.recv().map_err(mpsc::RecvTimeoutError::from)
                } else {
                    cmd_rx.recv_timeout(Duration::from_millis(10))
                };
                match cmd {
                    Ok(cmd) => {
                        // cleared before `Seeked` tells the engine
                        ended.store(false, Ordering::SeqCst);
                        apply!(cmd);
                    }
                    Err(mpsc::RecvTimeoutError::Disconnected) => return,
                    Err(mpsc::RecvTimeoutError::Timeout) if prod.is_empty() => {
                        let _ = msg_tx.send(WorkerMsg::EndOfTrack);
                        told = true;
                    }
                    Err(mpsc::RecvTimeoutError::Timeout) => {}
                }
            }
        }
    });
    WorkerHandle {
        msg_rx,
        cmd_tx,
        join: Some(handle),
        ended,
        opening,
    }
}
