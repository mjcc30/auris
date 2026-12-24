//! Per-track decode worker: opens the URI, decodes into the ring and
//! reports to the engine (`WorkerMsg`).

mod ring;

use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, mpsc};
use std::thread::JoinHandle;
use std::time::Duration;

use auris_sources::SourcesManager;
use ringbuf::traits::Observer;

use crate::decoder::{Chunk, Decoder, OutputSpec, TrackMeta, open_decoder_with_path};
use crate::output::{Cons, Prod, make_ring};

use super::{CHUNK_FRAMES, RING_CHUNKS};

pub(in crate::engine) use ring::*;

pub(in crate::engine) enum WorkerCmd {
    Seek(f64),
    /// Loudness normalization gain applied to PCM samples (1.0 = neutral).
    SetGain(f32),
    /// Automix (#121): holds the decoded chunks until the BPM then the
    /// tempo_ratio sent by the engine (nothing is pushed to the ring before that).
    SetAutomix,
    /// Automix (#121): tempo-stretch applied to the whole stream B (1.0 = none).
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
}

/// Next track preloaded (crossfade / gapless), waiting for promotion.
pub(in crate::engine) struct PendingNext {
    pub(in crate::engine) worker: WorkerHandle,
    pub(in crate::engine) index: usize,
    pub(in crate::engine) uri: String,
    /// Automix (#121): `Ready` payload set aside while waiting for B's BPM.
    pub(in crate::engine) ready: Option<Box<PendingReady>>,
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
/// indefinitely — no command would be processed and no error surfaced.
pub(in crate::engine) const STOP_JOIN_TIMEOUT: Duration = Duration::from_millis(3000);

impl WorkerHandle {
    pub(in crate::engine) fn stop(mut self) {
        let _ = self.cmd_tx.send(WorkerCmd::Stop);
        if let Some(j) = self.join.take() {
            let deadline = std::time::Instant::now() + STOP_JOIN_TIMEOUT;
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
                    tracing::warn!(
                        "worker did not exit within {:?}: detached (blocked I/O?)",
                        STOP_JOIN_TIMEOUT
                    );
                    return;
                }
                std::thread::sleep(Duration::from_millis(10));
            }
        }
    }
}

/// Starts the decode worker for a track. The chunks pushed by the worker
/// are tagged with the *current* generation (read at each push): a seek
/// that bumps the generation thus purges the old chunks still in the ring.
pub(in crate::engine) fn spawn_worker(
    sources: Arc<SourcesManager>,
    uri: String,
    generation: Arc<AtomicU64>,
    prefetch: bool,
    dsd_pcm: bool,
) -> (
    mpsc::Receiver<WorkerMsg>,
    mpsc::Sender<WorkerCmd>,
    JoinHandle<()>,
) {
    let (msg_tx, msg_rx) = mpsc::channel();
    let (cmd_tx, cmd_rx) = mpsc::channel();
    let handle = std::thread::spawn(move || {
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
        let reader = match rt.block_on(async {
            if prefetch {
                sources.open_uri_prefetch(&uri).await
            } else {
                sources.open_uri(&uri).await
            }
        }) {
            Ok(r) => r,
            Err(e) => {
                let _ = msg_tx.send(WorkerMsg::Error(format!(
                    "ouverture {}: {e}",
                    auris_core::public_link(&uri)
                )));
                return;
            }
        };
        let ext = uri
            .rsplit('.')
            .next()
            .unwrap_or("")
            .split(['?', '#'])
            .next()
            .unwrap_or("")
            .to_string();
        // Local path if the source is a local/USB mount: the ffmpeg fallback
        // then seeks natively in the container instead of re-decoding (#54).
        let local_path = sources.local_path_for_uri(&uri);
        let mut decoder: Box<dyn Decoder> =
            match open_decoder_with_path(reader, &ext, TrackMeta::default(), local_path) {
                Ok(d) => d,
                Err(e) => {
                    let _ = msg_tx.send(WorkerMsg::Error(format!(
                        "decode {}: {e}",
                        auris_core::public_link(&uri)
                    )));
                    return;
                }
            };
        if dsd_pcm && decoder.spec().is_dsd_dop {
            decoder = Box::new(crate::dsd_pcm::DsdPcmDecoder::new(decoder));
        }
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
        let mut pushed_frames = 0usize;
        let mut gain: f32 = 1.0;
        // Automix (#121): on-board BPM detection + tempo-stretch of the stream.
        let mut automix = false;
        let mut bpm_buf: Vec<f32> = Vec::new();
        let bpm_target = (spec.rate as f64 * crate::automix::ANALYSIS_SECS) as usize;
        let mut bpm_sent = false;
        let mut hold: Vec<Chunk> = Vec::new();
        let mut stretch: Option<crate::automix::WsolaStream> = None;
        loop {
            match cmd_rx.try_recv() {
                Ok(WorkerCmd::Seek(s)) => {
                    if let Err(e) = decoder.seek(s) {
                        let _ = msg_tx.send(WorkerMsg::Error(format!("seek: {e}")));
                    }
                    let _ = msg_tx.send(WorkerMsg::Seeked(s));
                }
                Ok(WorkerCmd::SetGain(g)) => gain = g,
                Ok(WorkerCmd::SetAutomix) => automix = true,
                Ok(WorkerCmd::SetTempoRatio(_)) => {} // consumed in wait_tempo_ratio
                Ok(WorkerCmd::Stop) | Err(mpsc::TryRecvError::Disconnected) => break,
                Err(mpsc::TryRecvError::Empty) => {}
            }
            match decoder.next_chunk(CHUNK_FRAMES) {
                Ok(Some(mut data)) => {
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
                                match wait_tempo_ratio(&cmd_rx, Duration::from_secs(5)) {
                                    Ok(Some(r)) => {
                                        if (r - 1.0).abs() > 1e-9 {
                                            stretch = Some(crate::automix::WsolaStream::new(r));
                                        }
                                    }
                                    Ok(None) => {}
                                    Err(()) => return,
                                }
                                let mut carried = None;
                                if !flush_hold(
                                    &mut hold,
                                    &mut stretch,
                                    &mut prod,
                                    &cmd_rx,
                                    &generation,
                                    &mut carried,
                                    &mut ready,
                                ) {
                                    return;
                                }
                                if let Some(c) = carried
                                    && !apply_carried_cmd(
                                        c,
                                        decoder.as_mut(),
                                        &msg_tx,
                                        &mut gain,
                                        &mut automix,
                                    )
                                {
                                    return;
                                }
                            }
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
                    if automix && !bpm_sent {
                        // hold: nothing is pushed before the BPM + tempo_ratio
                        hold.push(Chunk {
                            generation: generation.load(Ordering::SeqCst),
                            data,
                        });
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
                                generation: generation.load(Ordering::SeqCst),
                                data: crate::decoder::ChunkData::F32(out),
                            }
                        }
                        (_, data) => Chunk {
                            generation: generation.load(Ordering::SeqCst),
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
                    if let Some(c) = carried
                        && !apply_carried_cmd(c, decoder.as_mut(), &msg_tx, &mut gain, &mut automix)
                    {
                        return;
                    }
                }
                Ok(None) => {
                    // track shorter than the analysis window: we still send
                    // the BPM (None if insufficient) to unblock
                    // the waiting engine (automix #121)
                    if !bpm_sent {
                        let bpm = crate::automix::estimate_bpm(&bpm_buf, spec.rate);
                        let _ = msg_tx.send(WorkerMsg::Bpm(bpm));
                        if automix {
                            match wait_tempo_ratio(&cmd_rx, Duration::from_secs(2)) {
                                Ok(Some(r)) => {
                                    if (r - 1.0).abs() > 1e-9 {
                                        stretch = Some(crate::automix::WsolaStream::new(r));
                                    }
                                }
                                Ok(None) => {}
                                Err(()) => return,
                            }
                            let mut carried = None;
                            if !flush_hold(
                                &mut hold,
                                &mut stretch,
                                &mut prod,
                                &cmd_rx,
                                &generation,
                                &mut carried,
                                &mut ready,
                            ) {
                                return;
                            }
                            if let Some(c) = carried
                                && !apply_carried_cmd(
                                    c,
                                    decoder.as_mut(),
                                    &msg_tx,
                                    &mut gain,
                                    &mut automix,
                                )
                            {
                                return;
                            }
                        }
                    }
                    // drains the stretcher (silence pad) to flush the OLA queue
                    if let Some(st) = stretch.as_mut() {
                        st.push(&vec![0.0f32; 4096]);
                        loop {
                            let out = st.pull(CHUNK_FRAMES * 4);
                            if out.is_empty() {
                                break;
                            }
                            let mut carried = None;
                            if !ready.before_push(&prod)
                                || !push_blocking(
                                    &mut prod,
                                    Chunk {
                                        generation: generation.load(Ordering::SeqCst),
                                        data: crate::decoder::ChunkData::F32(out),
                                    },
                                    &cmd_rx,
                                    &mut carried,
                                )
                            {
                                return;
                            }
                            if let Some(c) = carried
                                && !apply_carried_cmd(
                                    c,
                                    decoder.as_mut(),
                                    &msg_tx,
                                    &mut gain,
                                    &mut automix,
                                )
                            {
                                return;
                            }
                        }
                    }
                    if !ready.poll(pushed_frames, true) {
                        return;
                    }
                    // End of decode: we wait for the audio callback to have emptied
                    // the ring before signaling EndOfTrack, otherwise the engine
                    // would stop playback while sound is still buffered.
                    loop {
                        match cmd_rx.try_recv() {
                            Ok(WorkerCmd::Stop) | Err(mpsc::TryRecvError::Disconnected) => return,
                            Ok(_) => {}
                            Err(mpsc::TryRecvError::Empty) => {}
                        }
                        if prod.is_empty() {
                            break;
                        }
                        std::thread::sleep(Duration::from_millis(10));
                    }
                    tracing::debug!(
                        "worker: EOF decode apres {pushed_frames} trames; occupied={} empty={}",
                        prod.occupied_len(),
                        prod.is_empty()
                    );
                    let _ = msg_tx.send(WorkerMsg::EndOfTrack);
                    break;
                }
                Err(e) => {
                    let _ = msg_tx.send(WorkerMsg::Error(e.to_string()));
                    break;
                }
            }
        }
    });
    (msg_rx, cmd_tx, handle)
}
