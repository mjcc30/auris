//! Playback engine: queue, commands, per-track decode worker,
//! bridge to the cpal output via a ring buffer, and position clock.

mod transport;

use std::collections::HashMap;
use std::sync::atomic::{AtomicBool, AtomicU8, AtomicU64, Ordering};
use std::sync::{Arc, Mutex, RwLock, mpsc};
use std::thread::JoinHandle;
use std::time::Duration;

use auris_core::{
    BrowserFrame, CamillaSettings, CamillaStatus, OutputMode, PlayStatus, PlaybackSettings,
    PlayerState, RepeatMode, Track, VolumeCurve, VolumeMode, WsEvent,
};
use auris_sources::SourcesManager;
use ringbuf::traits::{Observer, Producer};
use tokio::sync::broadcast;

use crate::camilla::{self, OutputChoice};
use crate::decoder::{Chunk, Decoder, OutputSpec, TrackMeta, open_decoder_with_path};
use crate::device_watch::{DeviceChange, DeviceWatch};
use crate::eq::{EqBandParams, EqConfig};
use crate::karaoke::KaraokeCfg;
use crate::lock;
use crate::mixer::{MixerCmd, MixerHandle, spawn_mixer};
use crate::output::{AudioOutput, Cons, Prod, make_ring};
use crate::shuffle;

mod output_device;

const RING_CHUNKS: usize = 96;
const CHUNK_FRAMES: usize = 8192;

/// Commands sent to the engine (dedicated thread).
#[derive(Debug)]
pub enum Command {
    PlayUri(String),
    PlayQueue(Vec<Track>, usize),
    Enqueue(Box<Track>),
    /// Inserts tracks right after the current track ("Play next").
    EnqueueNext,
    Pause,
    Resume,
    Stop,
    Next,
    Prev,
    Seek(f64),
    SetVolume(u8),
    SetMuted(bool),
    SetRepeat(RepeatMode),
    SetShuffle(bool),
    ClearQueue,
    /// Replaces the queue AFTER the current track, keeping it (Flow #120).
    ReplaceUpcoming(Vec<Track>),
    RemoveQueueItem(usize),
    /// Moves the track `from` to position `to` in the queue (MPD `move`).
    MoveQueueItem {
        from: usize,
        to: usize,
    },
    /// Plays the track at the given index of the queue (exposed for socket.io #45).
    PlayQueueIndex(usize),
    SelectDevice(Option<String>),
    ApplyPlayback(Box<PlaybackSettings>),
    /// Applies the CamillaDSP bridge settings (#82): probes the instance,
    /// selects the profile, reroutes the output (loopback/pipe) or falls back
    /// to the internal DSP.
    ApplyCamilla(Box<CamillaSettings>),
    SetOutputMode(OutputMode),
    /// Cast output (#28): like Browser, but labelled `cast:<name>` and
    /// persisted as such (audio_device).
    SetCastOutput(Option<String>),
    SetExclusive(bool),
    /// The queue saved before a restart is back (#837): publishes it.
    QueueRestored,
}

enum WorkerCmd {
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

struct WorkerHandle {
    msg_rx: mpsc::Receiver<WorkerMsg>,
    cmd_tx: mpsc::Sender<WorkerCmd>,
    join: Option<JoinHandle<()>>,
}

/// Next track preloaded (crossfade / gapless), waiting for promotion.
struct PendingNext {
    worker: WorkerHandle,
    index: usize,
    uri: String,
    /// Automix (#121): `Ready` payload set aside while waiting for B's BPM.
    ready: Option<Box<PendingReady>>,
}

/// `WorkerMsg::Ready` payload of a preloaded track, waiting for promotion.
struct PendingReady {
    spec: OutputSpec,
    meta: Box<TrackMeta>,
    duration: Option<f64>,
    cons: Cons,
}

/// Max time `WorkerHandle::stop` waits for the worker to exit before
/// detaching it (#770): a worker blocked in a long I/O read (network
/// stream, slow disk) must not freeze the engine thread in `join()`
/// indefinitely — no command would be processed and no error surfaced.
const STOP_JOIN_TIMEOUT: Duration = Duration::from_millis(3000);

impl WorkerHandle {
    fn stop(mut self) {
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
/// Pushes a chunk into the ring, blocking until success; returns false
/// if a Stop (or the disconnection) arrives while waiting. A non-Stop command
/// received while blocked is NOT swallowed (#561): it is handed back via
/// `carried` and the in-flight chunk is dropped (it predates a seek).
fn push_blocking(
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

/// Applies a command that arrived while the ring was full (#561) — a seek
/// right after play must reach the decoder, not be dropped. Returns false on Stop.
fn apply_carried_cmd(
    cmd: WorkerCmd,
    decoder: &mut dyn Decoder,
    msg_tx: &mpsc::Sender<WorkerMsg>,
    gain: &mut f32,
    automix: &mut bool,
) -> bool {
    match cmd {
        WorkerCmd::Stop => false,
        WorkerCmd::Seek(s) => {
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
        WorkerCmd::SetTempoRatio(_) => true,
    }
}

/// Waits for the engine's tempo_ratio after sending the BPM (automix, #121).
/// Ok(Some(r)) = ratio received, Ok(None) = timeout, Err = Stop/disconnect.
fn wait_tempo_ratio(cmd_rx: &mpsc::Receiver<WorkerCmd>, wait: Duration) -> Result<Option<f64>, ()> {
    let deadline = std::time::Instant::now() + wait;
    loop {
        let now = std::time::Instant::now();
        if now >= deadline {
            return Ok(None);
        }
        match cmd_rx.recv_timeout(deadline - now) {
            Ok(WorkerCmd::SetTempoRatio(r)) => return Ok(Some(r)),
            Ok(WorkerCmd::Stop) => return Err(()),
            Ok(_) => {}
            Err(mpsc::RecvTimeoutError::Timeout) => return Ok(None),
            Err(mpsc::RecvTimeoutError::Disconnected) => return Err(()),
        }
    }
}

/// Flushes the held chunks into the ring, through the stretcher if active.
fn flush_hold(
    hold: &mut Vec<Chunk>,
    stretch: &mut Option<crate::automix::WsolaStream>,
    prod: &mut Prod,
    cmd_rx: &mpsc::Receiver<WorkerCmd>,
    generation: &Arc<AtomicU64>,
    carried: &mut Option<WorkerCmd>,
    ready: &mut ReadyGate,
) -> bool {
    for chunk in hold.drain(..) {
        let chunk = match (stretch.as_mut(), chunk.data) {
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
        if !ready.before_push(prod) || !push_blocking(prod, chunk, cmd_rx, carried) {
            return false;
        }
    }
    true
}

fn preroll_satisfied(pushed_frames: usize, required_frames: usize, track_finished: bool) -> bool {
    pushed_frames >= required_frames || track_finished
}

/// Frames to buffer before announcing `Ready` (#578): 2 s for a played (not
/// prefetched) Archive stream. No cap needed: `ReadyGate::before_push` releases
/// `Ready` as soon as the ring is full.
fn preroll_frames(prefetch: bool, archive_preroll: bool, rate: u32) -> usize {
    if prefetch || !archive_preroll {
        return 0;
    }
    rate as usize * 2
}

/// Holds the `WorkerMsg::Ready` payload until the pre-roll is buffered (#578).
struct ReadyGate {
    msg_tx: mpsc::Sender<WorkerMsg>,
    spec: OutputSpec,
    duration: Option<f64>,
    preroll_frames: usize,
    pending: Option<(Box<TrackMeta>, Cons)>,
}

impl ReadyGate {
    /// Sends `Ready` at most once, as soon as `pushed_frames` covers the
    /// pre-roll or `force` is set (track fully decoded, ring full). Returns
    /// false when the engine dropped the receiver: the worker must stop.
    fn poll(&mut self, pushed_frames: usize, force: bool) -> bool {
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
    fn before_push(&mut self, prod: &Prod) -> bool {
        self.poll(0, prod.is_full())
    }
}

fn spawn_worker(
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
                let _ = msg_tx.send(WorkerMsg::Error(format!("ouverture {uri}: {e}")));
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
                    let _ = msg_tx.send(WorkerMsg::Error(format!("decode {uri}: {e}")));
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

/// Callback uri -> loudness normalization gain (None = no gain).
pub type LoudnessLookup = Arc<dyn Fn(&str) -> Option<f32> + Send + Sync>;

struct Engine {
    sources: Arc<SourcesManager>,
    cmd_rx: mpsc::Receiver<Command>,
    state: Arc<RwLock<PlayerState>>,
    events: broadcast::Sender<WsEvent>,
    volume: Arc<AtomicU8>,
    max_volume: Arc<AtomicU8>,
    /// 0 = logarithmic, 1 = linear.
    curve: Arc<AtomicU8>,
    /// 0 = software, 1 = bit-perfect (disabled).
    vol_mode: Arc<AtomicU8>,
    muted: Arc<AtomicBool>,
    frames_out: Arc<AtomicU64>,
    generation: Arc<AtomicU64>,
    cur_rate: Arc<AtomicU64>,
    output: Option<AudioOutput>,
    device_name: Option<String>,
    /// Last reconnection attempt after the exclusive stream was invalidated
    /// (anti-spam guard if the device dies in a loop).
    exclusive_recover_at: Option<std::time::Instant>,
    /// Anti-stall watchdog: detects silent/stuck non-live playback.
    stall: crate::stall::StallWatchdog,
    /// 0 = local DAC, 1 = "Play here" (browser).
    out_mode: Arc<AtomicU8>,
    /// Exclusive WASAPI mode requested (Windows, bit-perfect).
    exclusive: Arc<AtomicBool>,
    browser_tx: broadcast::Sender<BrowserFrame>,
    browser_spec: Arc<RwLock<Option<(u32, u16)>>>,
    /// Parametric EQ config, pushed hot (versioned).
    eq: Arc<RwLock<EqConfig>>,
    /// Karaoke "Sing" (#119), pushed hot from the playback settings.
    karaoke: Arc<RwLock<KaraokeCfg>>,
    worker: Option<WorkerHandle>,
    /// Mixer of the current track (crossfade / gapless to the next one).
    mixer: Option<MixerHandle>,
    /// EndOfTrack received but waiting for the output ring to be drained.
    pending_eot: bool,
    /// Next track preloaded, waiting for promotion.
    pending_next: Option<PendingNext>,
    cur_spec: Option<OutputSpec>,
    pending_uri: Option<String>,
    seek_after_ready: Option<f64>,
    /// Chained crossfade duration in ms (0 = direct transition).
    crossfade_ms: Arc<AtomicU64>,
    /// Automix beat-matched (#121): beat-aligned crossfade + tempo-stretch.
    automix_on: Arc<AtomicBool>,
    /// Max Automix crossfade duration in ms (0–12 s).
    automix_max_ms: Arc<AtomicU64>,
    /// Estimated BPM per uri (workers, after ~ANALYSIS_SECS of decoding, #121).
    bpm: Arc<Mutex<HashMap<String, f64>>>,
    /// URIs that failed to open/decode since the last successful `Ready`.
    /// An unreadable track must not retry forever: with repeat on,
    /// `next_index()` can return the same index again and the UI would stay
    /// stuck on "playing" at 0:00 (#550).
    error_streak: Vec<String>,
    /// URI of the next track whose preload was dropped for a persistent
    /// reason (incompatible format or decode error): `maybe_preload` must
    /// not retry it every engine tick (~200 ms) for the same current track
    /// (#796). A drop due to a transient reason (pause) sets no guard, so
    /// the preload is retried after resume. Cleared when the current track
    /// changes.
    preload_dropped_uri: Option<String>,
    /// Preloading of the next track (gapless).
    gapless: Arc<AtomicBool>,
    /// Loudness gain lookup per uri (R128 normalization, #37).
    loudness_lookup: Arc<RwLock<Option<LoudnessLookup>>>,
    /// CamillaDSP bridge settings (#82), applied to the last command.
    camilla: CamillaSettings,
    /// Last probed CamillaDSP status (shared with the web layer).
    camilla_status: Arc<RwLock<CamillaStatus>>,
    /// true = processing delegated to CamillaDSP: internal EQ and loudness gain
    /// short-circuited (CamillaDSP does the DSP), shared with the web layer.
    dsp_external: Arc<AtomicBool>,
    /// DAC chosen by the user: the output goes back to it after a CamillaDSP
    /// delegation or after the DAC was switched off.
    home_device: Option<String>,
    device_watch: DeviceWatch,
    /// Another program plays on the DAC too: release it on stop.
    dac_shared: Arc<AtomicBool>,
    /// The chosen DAC came back and must be reopened (not while paused).
    home_is_back: bool,
    /// Last playback settings received (to reapply the EQ on fallback).
    playback: PlaybackSettings,
    /// The DAC refused the DoP stream (DSD512, rate out of range): the track
    /// restarts converted to PCM; cleared once a stream opens (#756).
    dsd_pcm_fallback: bool,
    rng: shuffle::XorShift,
    /// Shuffle cycle order (#838): permutation + cursor, shared with the
    /// public handle (synchronous queue edits, queue.json persistence).
    /// Kept out of the public `PlayerState`. `Some` only while shuffle is on.
    ///
    /// Lock ordering (#838 iter 3): whenever both `state` and `shuffle_order`
    /// are needed, `state` is taken first and `shuffle_order` inside its
    /// critical section — never the reverse. This keeps every queue+order
    /// mutation atomic so the permutation invariant (order is a permutation
    /// of `0..queue.len()`) cannot be broken by an interleaved mutation from
    /// another thread. Taking `shuffle_order` alone (cursor sync, persistence
    /// read) is fine: it is a leaf lock.
    shuffle_order: Arc<RwLock<Option<shuffle::ShuffleOrder>>>,
}

impl Engine {
    /// DSD goes out as PCM when asked, when the output cannot carry DoP (#753),
    /// or when the DAC refused the DoP stream of this track (#756).
    fn dsd_pcm(&self) -> bool {
        self.playback.dsd_mode == auris_core::DsdMode::Pcm
            || self.out_mode.load(Ordering::SeqCst) == 1
            || self.dsd_pcm_fallback
    }

    fn publish(&self) {
        let st = lock::read(&self.state).clone();
        let _ = self.events.send(WsEvent::state(&st));
    }

    fn publish_msg(&self, kind: &str, msg: &str) {
        if kind != "info" {
            tracing::warn!("{msg}");
        }
        let _ = self.events.send(WsEvent::message(kind, msg));
    }

    fn set_status(&self, status: PlayStatus) {
        lock::write(&self.state).status = status;
    }

    fn start_track(&mut self, uri: String, seek_after: Option<f64>) {
        self.generation.fetch_add(1, Ordering::SeqCst);
        self.frames_out.store(0, Ordering::SeqCst);
        self.seek_after_ready = seek_after;
        self.pending_uri = Some(uri.clone());
        self.pending_eot = false;
        self.preload_dropped_uri = None;
        {
            let mut st = lock::write(&self.state);
            st.is_live = false;
            st.stream_title = None;
        }
        if let Some(p) = self.pending_next.take() {
            p.worker.stop();
        }
        if let Some(m) = self.mixer.take() {
            m.stop();
        }
        if let Some(w) = self.worker.take() {
            w.stop();
        }
        let gain = lock::read(&self.loudness_lookup)
            .as_ref()
            .and_then(|f| f(&uri))
            .unwrap_or(1.0);
        let (msg_rx, cmd_tx, join) = spawn_worker(
            self.sources.clone(),
            uri,
            self.generation.clone(),
            false,
            self.dsd_pcm(),
        );
        // DSP delegated to CamillaDSP (#82): no internal loudness gain (CamillaDSP handles the level)
        let gain = if self.dsp_external.load(Ordering::SeqCst) {
            1.0
        } else {
            gain
        };
        let _ = cmd_tx.send(WorkerCmd::SetGain(gain));
        self.worker = Some(WorkerHandle {
            msg_rx,
            cmd_tx,
            join: Some(join),
        });
    }

    fn stop_playback(&mut self) {
        self.pending_eot = false;
        self.preload_dropped_uri = None;
        if let Some(p) = self.pending_next.take() {
            p.worker.stop();
        }
        if let Some(m) = self.mixer.take() {
            m.stop();
        }
        if let Some(w) = self.worker.take() {
            w.stop();
        }
        // before closing the stream: the sound fades out first (#815)
        self.generation.fetch_add(1, Ordering::SeqCst);
        if let Some(o) = &mut self.output {
            if self.dac_shared.load(Ordering::SeqCst) {
                o.close();
            } else {
                o.stop();
            }
        }
        self.frames_out.store(0, Ordering::SeqCst);
        let mut st = lock::write(&self.state);
        st.status = PlayStatus::Stopped;
        st.position_secs = 0.0;
        st.queue_index = None;
        st.is_live = false;
        st.stream_title = None;
        drop(st);
        self.publish();
    }

    /// Anti-stall watchdog: while playing (outside live streams), if no sample
    /// has come out for 15 s, the source or the decoder is stuck (NAS off,
    /// cable pulled, hanging network read...) — we warn the user instead
    /// of leaving the UI frozen on "playing" at 0:00. Network sources now
    /// have a timeout (see auris-sources): the error then propagates.
    fn check_playback_stall(&mut self) {
        let (status, is_live) = {
            let st = lock::read(&self.state);
            (st.status, st.is_live)
        };
        let frames = self.frames_out.load(Ordering::SeqCst);
        if self.stall.poll_at(
            status == PlayStatus::Playing,
            is_live,
            frames,
            std::time::Instant::now(),
        ) {
            tracing::warn!(
                "lecture bloquée: aucun échantillon depuis 15 s (source ou décodeur bloqué)"
            );
            self.publish_msg(
                "warning",
                "lecture bloquée — la source ne répond plus (NAS/réseau) ? Réessayez ou changez de piste.",
            );
        }
    }

    fn handle_command(&mut self, cmd: Command) {
        match cmd {
            Command::PlayUri(uri) => {
                let t = crate::track_meta::track_from_uri(&uri, &TrackMeta::default(), None);
                {
                    let mut st = lock::write(&self.state);
                    st.queue = vec![t.clone()];
                    st.queue_index = Some(0);
                    // #770: same as play_queue_index — show the requested
                    // track now, not the previous one frozen until Ready.
                    st.current = Some(t.clone());
                    st.position_secs = 0.0;
                    st.duration_secs = t.duration_secs.unwrap_or(0.0);
                    // a single-track queue: fresh shuffle cycle (#838).
                    // Lock ordering: state → shuffle_order (#838 iter 3).
                    *lock::write(&self.shuffle_order) = None;
                }
                self.start_track(uri, None);
                self.set_status(PlayStatus::Playing);
                self.publish();
            }
            Command::PlayQueue(tracks, idx) => {
                {
                    let mut st = lock::write(&self.state);
                    st.queue = tracks;
                    st.queue_index = Some(idx.min(st.queue.len().saturating_sub(1)));
                    // a new queue: fresh shuffle cycle (#838).
                    // Lock ordering: state → shuffle_order (#838 iter 3).
                    *lock::write(&self.shuffle_order) = None;
                }
                self.play_queue_index(idx);
            }
            Command::PlayQueueIndex(idx) => {
                self.play_queue_index(idx);
            }
            Command::Enqueue(_t) => {
                // the state is already updated synchronously by PlayerEngine::enqueue;
                // we only publish the WebSocket event.
                let q = lock::read(&self.state).queue.clone();
                let _ = self.events.send(WsEvent::queue(&q));
            }
            Command::EnqueueNext => {
                // the state is already updated synchronously by
                // PlayerEngine::enqueue_next; we only publish the WebSocket event.
                let q = lock::read(&self.state).queue.clone();
                let _ = self.events.send(WsEvent::queue(&q));
            }
            Command::Pause => self.pause(),
            Command::Resume => self.resume(),
            Command::QueueRestored => {
                let q = lock::read(&self.state).queue.clone();
                let _ = self.events.send(WsEvent::queue(&q));
                self.publish();
            }
            Command::Stop => self.stop_playback(),
            Command::Next => {
                if let Some(i) = self.next_index() {
                    self.play_queue_index(i);
                } else {
                    self.stop_playback();
                }
            }
            Command::Prev => {
                if let Some(i) = self.prev_index() {
                    self.play_queue_index(i);
                }
            }
            Command::Seek(secs) => {
                // a live stream has no fixed position: seek ignored
                if lock::read(&self.state).is_live {
                    return;
                }
                let dur = lock::read(&self.state).duration_secs;
                let secs = secs.max(0.0).min(if dur > 0.0 { dur } else { f64::MAX });
                // preload in progress: we cancel it (the seek breaks the crossfade)
                if let Some(p) = self.pending_next.take() {
                    p.worker.stop();
                }
                self.pending_eot = false;
                let rate = self.cur_rate.load(Ordering::SeqCst).max(1);
                if let Some(m) = &self.mixer {
                    let _ = m.cmd_tx.send(MixerCmd::CancelCrossfade);
                    let _ = m
                        .cmd_tx
                        .send(MixerCmd::SetCount((secs * rate as f64) as u64));
                }
                // generation bump: the chunks still buffered (old generation)
                // are purged by the mixer and the callback
                self.generation.fetch_add(1, Ordering::SeqCst);
                if let Some(w) = &self.worker {
                    let _ = w.cmd_tx.send(WorkerCmd::Seek(secs));
                }
                self.frames_out
                    .store((secs * rate as f64) as u64, Ordering::SeqCst);
                lock::write(&self.state).position_secs = secs;
                self.publish();
            }
            Command::SetVolume(v) => {
                let max = self.max_volume.load(Ordering::SeqCst).max(1);
                let v = v.min(max);
                self.volume.store(v, Ordering::SeqCst);
                lock::write(&self.state).volume = v;
                self.publish();
            }
            Command::ApplyPlayback(p) => {
                self.playback = p.as_ref().clone();
                self.max_volume.store(p.max_volume.max(1), Ordering::SeqCst);
                self.curve.store(
                    if p.volume_curve == VolumeCurve::Linear {
                        1
                    } else {
                        0
                    },
                    Ordering::SeqCst,
                );
                self.vol_mode.store(
                    if p.volume_mode == VolumeMode::Disabled {
                        1
                    } else {
                        0
                    },
                    Ordering::SeqCst,
                );
                let mut st = lock::write(&self.state);
                st.max_volume = p.max_volume;
                st.volume_mode = match p.volume_mode {
                    VolumeMode::Disabled => "disabled".into(),
                    VolumeMode::Software => "software".into(),
                };
                // re-clamps the current volume to the new max
                let v = st.volume.min(p.max_volume.max(1));
                st.volume = v;
                drop(st);
                self.volume.store(v, Ordering::SeqCst);
                self.crossfade_ms.store(
                    (p.crossfade_secs.clamp(0.0, 12.0) * 1000.0) as u64,
                    Ordering::SeqCst,
                );
                self.automix_on.store(p.automix, Ordering::SeqCst);
                self.automix_max_ms
                    .store((p.automix_max_secs.min(12) as u64) * 1000, Ordering::SeqCst);
                self.gapless.store(p.gapless, Ordering::SeqCst);
                // Parametric EQ: hot update (version bump -> chain rebuilt).
                // Short-circuited if the DSP is delegated to CamillaDSP (#82).
                let dsp_ext = self.dsp_external.load(Ordering::SeqCst);
                {
                    let mut k = lock::write(&self.karaoke);
                    k.enabled = p.karaoke && !dsp_ext;
                    k.intensity = p.karaoke_intensity;
                }
                let bands =
                    p.eq.bands
                        .iter()
                        .map(|b| EqBandParams {
                            freq_hz: b.freq_hz,
                            gain_db: b.gain_db,
                        })
                        .collect();
                lock::write(&self.eq).set_params(p.eq.enabled && !dsp_ext, bands);
                self.publish();
            }
            Command::ApplyCamilla(c) => {
                self.apply_camilla(*c);
                self.publish();
            }
            Command::SetMuted(m) => {
                self.muted.store(m, Ordering::SeqCst);
                lock::write(&self.state).muted = m;
                self.publish();
            }
            Command::SetRepeat(r) => {
                lock::write(&self.state).repeat = r;
                self.publish();
            }
            Command::SetShuffle(s) => {
                {
                    let mut st = lock::write(&self.state);
                    st.shuffle = s;
                    if !s {
                        // leaving shuffle: the cycle order is dropped (#838).
                        // Lock ordering: state → shuffle_order (#838 iter 3).
                        *lock::write(&self.shuffle_order) = None;
                    }
                }
                self.publish();
            }
            Command::ClearQueue => {
                self.stop_playback();
                let q = {
                    let mut st = lock::write(&self.state);
                    st.queue.clear();
                    // Lock ordering: state → shuffle_order (#838 iter 3).
                    *lock::write(&self.shuffle_order) = None;
                    st.queue.clone()
                };
                let _ = self.events.send(WsEvent::queue(&q));
            }
            Command::ReplaceUpcoming(tracks) => {
                let q = {
                    let mut st = lock::write(&self.state);
                    let kept = match st.queue_index {
                        Some(idx) if idx < st.queue.len() => {
                            let head: Vec<Track> = st.queue[..=idx].to_vec();
                            st.queue = head.into_iter().chain(tracks).collect();
                            Some(idx)
                        }
                        _ => {
                            st.queue = tracks;
                            st.queue_index = Some(0);
                            None
                        }
                    };
                    let new_len = st.queue.len();
                    // the shuffle cycle keeps the tracks still in the kept head
                    // and appends the new ones (#838); a wholesale replacement
                    // starts a fresh cycle. Lock ordering: state → shuffle_order
                    // (#838 iter 3): the order lock is taken inside the state
                    // critical section so queue+order stay atomic.
                    let mut guard = lock::write(&self.shuffle_order);
                    match kept {
                        Some(idx) => {
                            if let Some(o) = guard.as_mut() {
                                o.on_replace_upcoming(idx, new_len);
                            }
                        }
                        None => *guard = None,
                    }
                    st.queue.clone()
                };
                let _ = self.events.send(WsEvent::queue(&q));
            }
            Command::RemoveQueueItem(i) => {
                let q = {
                    let mut st = lock::write(&self.state);
                    if i < st.queue.len() {
                        st.queue.remove(i);
                        if let Some(qi) = st.queue_index {
                            if qi == i {
                                st.queue_index = None;
                            } else if qi > i {
                                st.queue_index = Some(qi - 1);
                            }
                        }
                    }
                    // the cycle drops the removed track, later indices shift
                    // (#838). Lock ordering: state → shuffle_order (#838 iter 3).
                    if let Some(o) = lock::write(&self.shuffle_order).as_mut() {
                        o.on_remove(i, st.queue_index);
                    }
                    st.queue.clone()
                };
                let _ = self.events.send(WsEvent::queue(&q));
                self.publish();
            }
            Command::MoveQueueItem { from, to } => {
                let q = {
                    let mut st = lock::write(&self.state);
                    let mut moved = false;
                    if from < st.queue.len() && to < st.queue.len() && from != to {
                        let t = st.queue.remove(from);
                        st.queue.insert(to, t);
                        if let Some(qi) = st.queue_index {
                            st.queue_index = Some(if qi == from {
                                to
                            } else if from < qi && to >= qi {
                                qi - 1
                            } else if from > qi && to <= qi {
                                qi + 1
                            } else {
                                qi
                            });
                        }
                        moved = true;
                    }
                    // the cycle remaps the queue indices, positions stay (#838).
                    // Lock ordering: state → shuffle_order (#838 iter 3).
                    if moved && let Some(o) = lock::write(&self.shuffle_order).as_mut() {
                        o.on_move(from, to, st.queue_index);
                    }
                    st.queue.clone()
                };
                let _ = self.events.send(WsEvent::queue(&q));
                self.publish();
            }
            Command::SelectDevice(name) => {
                match AudioOutput::new(name.as_deref()) {
                    Ok(out) => {
                        // manual choice of a DAC: we leave the
                        // CamillaDSP delegation (#82) and we remember this DAC as "home"
                        self.dsp_external.store(false, Ordering::SeqCst);
                        self.home_device = name.clone();
                        self.device_watch = DeviceWatch::default();
                        self.home_is_back = false;
                        self.adopt_output(out, name);
                    }
                    Err(e) => self.publish_msg("error", &format!("peripherique audio: {e}")),
                }
                self.publish();
            }
            Command::SetOutputMode(m) => {
                self.out_mode.store(
                    if matches!(m, OutputMode::Browser | OutputMode::Cast) {
                        1
                    } else {
                        0
                    },
                    Ordering::SeqCst,
                );
                lock::write(&self.state).output_mode = m;
                // #656: a browser-only output has no DAC; going back to Local
                // must reopen one, or the PCM keeps going to the browser.
                if m == OutputMode::Local
                    && !self.dsp_external.load(Ordering::SeqCst)
                    && self.output.as_ref().is_some_and(|o| !o.has_device())
                {
                    let home = self
                        .home_device
                        .clone()
                        .or_else(|| self.device_name.clone())
                        .filter(|d| !d.starts_with("cast:"));
                    match AudioOutput::new(home.as_deref()) {
                        Ok(out) => self.adopt_output(out, home),
                        Err(e) => self.publish_msg("error", &format!("peripherique audio: {e}")),
                    }
                }
                self.publish();
            }
            Command::SetCastOutput(name) => {
                // Hot switch to a Chromecast (#28): the DAC is muted and the
                // PCM goes to /cast/stream (same path as "Play here"), the
                // current track is replayed at its position like a DAC change.
                self.out_mode.store(1, Ordering::SeqCst);
                let label = name
                    .as_deref()
                    .map(|n| format!("cast:{n}"))
                    .or_else(|| self.device_name.clone().filter(|d| d.starts_with("cast:")));
                let pos = lock::read(&self.state).position_secs;
                let uri = lock::read(&self.state)
                    .current
                    .as_ref()
                    .map(|t| t.uri.clone());
                {
                    let mut st = lock::write(&self.state);
                    st.output_mode = OutputMode::Cast;
                    st.audio_device = label.clone();
                }
                self.device_name = label;
                let out = AudioOutput::browser_only(&self.remote_output_label());
                if let Some(uri) = uri {
                    if lock::read(&self.state).status != PlayStatus::Stopped {
                        self.output = Some(out);
                        self.start_track(uri, Some(pos));
                    } else {
                        self.output = Some(out);
                    }
                } else {
                    self.output = Some(out);
                }
                self.publish();
            }
            Command::SetExclusive(on) => {
                self.exclusive.store(on, Ordering::SeqCst);
                if let Some(out) = &mut self.output {
                    out.set_exclusive(on);
                }
                self.publish();
            }
        }
    }

    /// Label of the remote (non-DAC) output: `cast:<name>` when casting
    /// (#28), the browser label otherwise.
    fn remote_output_label(&self) -> String {
        let st = lock::read(&self.state);
        if st.output_mode == OutputMode::Cast {
            st.audio_device
                .clone()
                .filter(|d| d.starts_with("cast:"))
                .unwrap_or_else(|| "Cast".to_string())
        } else {
            "Navigateur (Jouer ici)".to_string()
        }
    }

    /// Applies the CamillaDSP bridge settings (#82): probes the instance over
    /// websocket, activates the requested profile, then delegates the output (loopback /
    /// pipe) or falls back to the internal DSP with a warning.
    fn apply_camilla(&mut self, c: CamillaSettings) {
        let was_delegated = self.dsp_external.load(Ordering::SeqCst);
        let mut status = if c.enabled && c.mode != auris_core::CamillaMode::Websocket {
            camilla::probe_blocking(c.ws_url.trim())
        } else if c.enabled {
            // websocket mode: still probe for the status / profile
            camilla::probe_blocking(c.ws_url.trim())
        } else {
            CamillaStatus::default()
        };
        // Select the requested profile when the instance is reachable.
        if c.enabled
            && status.reachable
            && let Some(p) = c
                .profile
                .as_deref()
                .map(str::trim)
                .filter(|p| !p.is_empty())
        {
            match camilla::select_profile_blocking(c.ws_url.trim(), p) {
                Ok(()) => {
                    self.publish_msg("info", &format!("CamillaDSP: profil « {p} » activé"));
                    status.active_profile = Some(p.to_string());
                }
                Err(e) => self.publish_msg(
                    "warning",
                    &format!("CamillaDSP: profil « {p} » non appliqué: {e}"),
                ),
            }
        }
        let reachable = status.reachable;
        let choice = camilla::resolve_output(&c, reachable);
        let mut delegated = false;
        let mut note: Option<String> = None;
        match &choice {
            OutputChoice::Delegate { target } => {
                if !was_delegated {
                    self.home_device = self.device_name.clone();
                }
                let out = if c.mode == auris_core::CamillaMode::Pipe {
                    Ok(AudioOutput::pipe(target))
                } else {
                    AudioOutput::new(Some(target))
                };
                match out {
                    Ok(o) => {
                        delegated = true;
                        self.dsp_external.store(true, Ordering::SeqCst);
                        self.adopt_output(o, Some(target.clone()));
                        note = Some(format!("CamillaDSP: sortie déléguée vers « {target} »"));
                    }
                    Err(e) => {
                        note = Some(format!(
                            "CamillaDSP: périphérique de capture « {target} » indisponible ({e}) — repli DSP interne"
                        ));
                        self.fallback_internal(&mut status);
                    }
                }
            }
            OutputChoice::Internal => {
                if c.enabled && !reachable && c.mode != auris_core::CamillaMode::Websocket {
                    let why = status
                        .error
                        .clone()
                        .unwrap_or_else(|| "instance injoignable".into());
                    if c.fallback_internal {
                        note = Some(format!(
                            "CamillaDSP injoignable ({why}) — repli sur le DSP interne"
                        ));
                    } else {
                        note = Some(format!(
                            "CamillaDSP injoignable ({why}) et repli interne désactivé — lecture sur la sortie courante sans DSP externe"
                        ));
                    }
                }
                if was_delegated {
                    // back to the internal DSP: we return to the "home" device
                    self.dsp_external.store(false, Ordering::SeqCst);
                    match AudioOutput::new(self.home_device.as_deref()) {
                        Ok(o) => self.adopt_output(o, self.home_device.clone()),
                        Err(e) => self.publish_msg(
                            "warning",
                            &format!("retour sortie « {:?} » impossible: {e}", self.home_device),
                        ),
                    }
                }
            }
        }
        if let Some(n) = &note {
            let kind = if n.contains("indisponible") || n.contains("injoignable") {
                "warning"
            } else {
                "info"
            };
            self.publish_msg(kind, n);
        }
        // reapply the internal EQ if we leave the delegation
        if was_delegated && !delegated {
            let dsp_ext = self.dsp_external.load(Ordering::SeqCst);
            lock::write(&self.karaoke).enabled = self.playback.karaoke && !dsp_ext;
            let bands = self
                .playback
                .eq
                .bands
                .iter()
                .map(|b| EqBandParams {
                    freq_hz: b.freq_hz,
                    gain_db: b.gain_db,
                })
                .collect();
            lock::write(&self.eq).set_params(self.playback.eq.enabled, bands);
        }
        self.camilla = c;
        status.reachable = reachable;
        *lock::write(&self.camilla_status) = status;
    }

    /// Fallback to the internal DSP: local DSP reactivated, "home" output.
    fn fallback_internal(&mut self, status: &mut CamillaStatus) {
        self.dsp_external.store(false, Ordering::SeqCst);
        lock::write(&self.karaoke).enabled = self.playback.karaoke;
        if let Ok(o) = AudioOutput::new(self.home_device.as_deref()) {
            self.adopt_output(o, self.home_device.clone());
        }
        lock::write(&self.eq).set_enabled(self.playback.eq.enabled);
        status
            .error
            .get_or_insert_with(|| "repli DSP interne".into());
    }

    fn handle_worker_msg(&mut self, msg: WorkerMsg) {
        match msg {
            WorkerMsg::Ready {
                spec,
                meta,
                duration,
                cons,
            } => {
                let uri = self.pending_uri.clone().unwrap_or_default();
                // decode started fine: forget previous open/decode failures (#550)
                self.error_streak.clear();
                // If the track comes from the queue (play_queue / playTrack), we
                // keep its real Track (library id) instead of
                // resynthesizing one with a random id — otherwise "Share" on the
                // current track returns "track not found".
                let queued = {
                    let st = lock::read(&self.state);
                    st.queue_index
                        .and_then(|i| st.queue.get(i))
                        .filter(|t| t.uri == uri)
                        .cloned()
                };
                let mut track = queued
                    .unwrap_or_else(|| crate::track_meta::track_from_uri(&uri, &meta, duration));
                if track.duration_secs.is_none() {
                    track.duration_secs = duration.or(meta.duration_secs);
                }
                if meta.format.is_some() {
                    track.format = meta.format;
                }
                if self.output.is_none() {
                    if self.out_mode.load(Ordering::SeqCst) == 1 {
                        // "Play here": the browser IS the output (DAC muted).
                        // We don't open a local device — otherwise an
                        // enumerated but unusable device (headless CI, WSL without a
                        // sound card) would make the stream and playback fail.
                        self.output = Some(AudioOutput::browser_only(&self.remote_output_label()));
                    } else {
                        match AudioOutput::new(self.device_name.as_deref()) {
                            Ok(mut o) => {
                                o.set_exclusive(self.exclusive.load(Ordering::SeqCst));
                                self.device_name = Some(o.name().to_string());
                                self.output = Some(o);
                            }
                            Err(e) => {
                                {
                                    // chosen DAC unavailable at startup (unplugged):
                                    // we fall back to the OS default output with a
                                    // published warning, rather than staying silent.
                                    match AudioOutput::new(None) {
                                        Ok(mut o) => {
                                            o.set_exclusive(self.exclusive.load(Ordering::SeqCst));
                                            self.publish_msg(
                                                "warning",
                                                &format!(
                                                "sortie audio: {e} — bascule sur « {} » (defaut)",
                                                o.name()
                                            ),
                                            );
                                            self.device_name = Some(o.name().to_string());
                                            self.output = Some(o);
                                        }
                                        Err(e2) => {
                                            self.publish_msg(
                                                "error",
                                                &format!("sortie audio: {e} / defaut: {e2}"),
                                            );
                                            return;
                                        }
                                    }
                                }
                            }
                        }
                    }
                }
                // Bridge worker -> mixer -> callback: the mixer handles the crossfade
                // to the next track in the same output ring.
                let (mixer, cons_out) = spawn_mixer(
                    self.generation.clone(),
                    RING_CHUNKS,
                    self.frames_out.clone(),
                );
                let _ = mixer.cmd_tx.send(MixerCmd::SetSource {
                    cons,
                    channels: spec.channels as usize,
                    rate: spec.rate,
                });
                self.mixer = Some(mixer);
                let build_res = {
                    let out = self.output.as_mut().unwrap();
                    out.set_dsd_native(self.playback.dsd_mode == auris_core::DsdMode::Native);
                    out.build_stream(
                        &spec,
                        cons_out,
                        self.volume.clone(),
                        self.muted.clone(),
                        self.frames_out.clone(),
                        self.generation.clone(),
                        self.max_volume.clone(),
                        self.curve.clone(),
                        self.vol_mode.clone(),
                        self.out_mode.clone(),
                        self.browser_tx.clone(),
                        self.eq.clone(),
                        self.karaoke.clone(),
                    )
                };
                if let Some(n) = self.output.as_mut().and_then(AudioOutput::take_notice) {
                    self.publish_msg("warning", &n);
                }
                if let Err(e) = build_res {
                    // A stream that won't open must not leave the UI on a
                    // phantom "playing" at position 0: we go back to Stopped and
                    // we publish the error. For a .dsf, we add the DoP hint if
                    // the WASAPI mix format is incompatible with the carrier.
                    let mut msg = format!("flux audio: {e}");
                    if spec.is_dsd_dop {
                        let mix = crate::wasapi_dop::device_mix_format(self.device_name.as_deref());
                        if let Some(hint) = crate::wasapi_dop::dop_mismatch_hint(mix, spec.rate) {
                            msg.push_str(&format!(" — {hint}"));
                        }
                        // DoP refused too (DSD512 is past every DoP carrier): same
                        // track, same DAC, converted to PCM (#756)
                        if !self.dsd_pcm_fallback {
                            self.dsd_pcm_fallback = true;
                            self.publish_msg("warning", &format!("{msg} — repli DSD vers PCM"));
                            let seek = self.seek_after_ready;
                            self.start_track(uri, seek);
                            return;
                        }
                    }
                    // If a specific device was selected and refuses the stream
                    // (e.g. "Not allowed" in Windows sound settings, or DAC
                    // unplugged), we relaunch the track on the OS default output
                    // with a warning, rather than staying silent.
                    let cur_name = self
                        .output
                        .as_ref()
                        .map(|o| o.name().to_string())
                        .unwrap_or_default();
                    let local_device = self.out_mode.load(Ordering::SeqCst) == 0
                        && self
                            .output
                            .as_ref()
                            .map(|o| o.has_device())
                            .unwrap_or(false);
                    if local_device
                        && !cur_name.is_empty()
                        && let Ok(mut o) = AudioOutput::new(None)
                    {
                        o.set_exclusive(self.exclusive.load(Ordering::SeqCst));
                        let def = o.name().to_string();
                        if def != cur_name {
                            self.publish_msg(
                                "warning",
                                &format!(
                                    "{msg} — bascule sur « {def} » (sortie par défaut de l'OS)"
                                ),
                            );
                            self.device_name = Some(def);
                            self.output = Some(o);
                            let seek = self.seek_after_ready;
                            self.start_track(uri, seek);
                            return;
                        }
                    }
                    self.publish_msg("error", &msg);
                    {
                        let mut st = lock::write(&self.state);
                        st.status = PlayStatus::Stopped;
                        st.position_secs = 0.0;
                    }
                    self.publish();
                    return;
                }
                self.dsd_pcm_fallback = false;
                let out = self.output.as_mut().unwrap();
                self.cur_spec = Some(spec);
                self.cur_rate.store(spec.rate as u64, Ordering::SeqCst);
                *lock::write(&self.browser_spec) = Some((spec.rate, u16::from(spec.channels)));
                let _ = self.browser_tx.send(BrowserFrame::Spec {
                    rate: spec.rate,
                    channels: u16::from(spec.channels),
                });
                {
                    let mut st = lock::write(&self.state);
                    st.current = Some(track);
                    st.duration_secs = duration.unwrap_or(0.0);
                    // unknown duration = live stream (webradio): infinite playback
                    st.is_live = duration.is_none() && meta.duration_secs.is_none();
                    st.stream_title = None;
                    st.position_secs = 0.0;
                    st.status = PlayStatus::Playing;
                    // stream without tags (line-in #75, raw stream): the
                    // decoder spec is authoritative for the format actually played
                    st.current_format = meta
                        .format
                        .or_else(|| Some(crate::spec_format::spec_format(spec)));
                    // Without a local device ("Play here" only), we keep the
                    // chosen device name rather than "Browser".
                    st.audio_device = if out.has_device() {
                        Some(out.name().to_string())
                    } else {
                        self.device_name.clone()
                    };
                    st.output_backend = out.backend().to_string();
                }
                if let Some(s) = self.seek_after_ready.take() {
                    if let Some(w) = &self.worker {
                        let _ = w.cmd_tx.send(WorkerCmd::Seek(s));
                    }
                    let rate = spec.rate.max(1) as f64;
                    self.frames_out.store((s * rate) as u64, Ordering::SeqCst);
                    lock::write(&self.state).position_secs = s;
                }
                self.publish();
            }
            WorkerMsg::Seeked(secs) => {
                let rate = self.cur_rate.load(Ordering::SeqCst).max(1);
                self.frames_out
                    .store((secs * rate as f64) as u64, Ordering::SeqCst);
                lock::write(&self.state).position_secs = secs;
                self.publish();
            }
            WorkerMsg::Bpm(bpm) => {
                if let Some(b) = bpm {
                    let uri = self.pending_uri.clone().unwrap_or_default();
                    tracing::debug!("engine: BPM {b:.1} pour {uri}");
                    lock::lock(&self.bpm).insert(uri, b);
                }
            }
            WorkerMsg::EndOfTrack => {
                tracing::debug!(
                    "engine: EndOfTrack recu, frames_out={} pos={:.2} — attente drain anneau de sortie",
                    self.frames_out.load(Ordering::SeqCst),
                    lock::read(&self.state).position_secs
                );
                // The worker signals EOF when ITS ring is empty, but the
                // mixer may have buffered the rest in the output ring:
                // we wait for it to be actually consumed (drained)
                // before transitioning, otherwise we would cut the end of the track.
                self.pending_eot = true;
            }
            WorkerMsg::Error(e) => {
                tracing::error!("worker: {e}");
                self.publish_msg("error", &e);
                // Skip to the next track, but never retry a URI that already
                // failed in this streak: with repeat on, next_index() can
                // return the same (dead) index forever and the UI would stay
                // stuck on "playing" at 0:00 (#550).
                let failed = self.pending_uri.clone().unwrap_or_default();
                if !failed.is_empty() && self.error_streak.contains(&failed) {
                    self.error_streak.clear();
                    self.stop_playback();
                    return;
                }
                if !failed.is_empty() {
                    self.error_streak.push(failed);
                }
                if let Some(i) = self.next_index() {
                    self.play_queue_index(i);
                } else {
                    self.stop_playback();
                }
            }
        }
    }

    /// Preloads the next track when the source position reaches
    /// `duration - crossfade - margin` (crossfade) or `duration - 1 s` (gapless only).
    fn maybe_preload(&mut self) {
        if self.pending_next.is_some() {
            return;
        }
        // Automix (#121): preload threshold based on the max automix crossfade.
        let am = self.automix_on.load(Ordering::SeqCst);
        let gapless = self.gapless.load(Ordering::SeqCst);
        let xf_ms = if am {
            self.automix_max_ms.load(Ordering::SeqCst)
        } else {
            self.crossfade_ms.load(Ordering::SeqCst)
        };
        if !gapless && xf_ms == 0 {
            return;
        }
        if lock::read(&self.state).status != PlayStatus::Playing {
            return;
        }
        let Some(mixer) = &self.mixer else { return };
        let rate = self.cur_rate.load(Ordering::SeqCst).max(1);
        let dur = lock::read(&self.state).duration_secs;
        if dur <= 0.0 {
            return; // live stream: no preload
        }
        let total = dur * rate as f64;
        let xf_frames = (xf_ms as f64 / 1000.0) * rate as f64;
        // open/decode margin for the next track
        let threshold = total - xf_frames - rate as f64;
        if (mixer.frames_pushed.load(Ordering::SeqCst) as f64) < threshold {
            return;
        }
        // peek only: the shuffle cursor must not move before the track
        // actually starts (#838)
        let Some(idx) = self.peek_next_index() else {
            return;
        };
        let uri = lock::read(&self.state)
            .queue
            .get(idx)
            .map(|t| t.uri.clone());
        let Some(uri) = uri else { return };
        // #796: don't retry a preload that was already dropped for this track.
        if self.preload_dropped_uri.as_deref() == Some(uri.as_str()) {
            return;
        }
        // same format only: the crossfade does not resample
        if let Some(cur) = self.cur_spec
            && cur.is_dsd_dop
        {
            return;
        }
        tracing::debug!("engine: préchargement piste suivante #{idx} ({uri})");
        let (msg_rx, cmd_tx, join) = spawn_worker(
            self.sources.clone(),
            uri.clone(),
            self.generation.clone(),
            true,
            self.dsd_pcm(),
        );
        let gain = lock::read(&self.loudness_lookup)
            .as_ref()
            .and_then(|f| f(&uri))
            .unwrap_or(1.0);
        // DSP delegated to CamillaDSP (#82): no internal loudness gain (CamillaDSP handles the level)
        let gain = if self.dsp_external.load(Ordering::SeqCst) {
            1.0
        } else {
            gain
        };
        let _ = cmd_tx.send(WorkerCmd::SetGain(gain));
        if am {
            // the worker will hold its chunks until the BPM then the tempo_ratio
            let _ = cmd_tx.send(WorkerCmd::SetAutomix);
        }
        self.pending_next = Some(PendingNext {
            worker: WorkerHandle {
                msg_rx,
                cmd_tx,
                join: Some(join),
            },
            index: idx,
            uri,
            ready: None,
        });
    }

    /// Automix guard (#121): if the crossfade start point is reached
    /// while B's BPM has not arrived yet, we finalize with what
    /// we know (bpm_a alone → ratio 1.0).
    fn maybe_finalize_pending(&mut self) {
        if !self.automix_on.load(Ordering::SeqCst) {
            return;
        }
        if !self
            .pending_next
            .as_ref()
            .map(|p| p.ready.is_some())
            .unwrap_or(false)
        {
            return;
        }
        let Some(mixer) = &self.mixer else { return };
        let rate = self.cur_rate.load(Ordering::SeqCst).max(1);
        let dur = lock::read(&self.state).duration_secs;
        if dur <= 0.0 {
            return;
        }
        let xf_ms = self.automix_max_ms.load(Ordering::SeqCst);
        let xf_frames = (xf_ms as f64 / 1000.0) * rate as f64;
        let start = (dur * rate as f64 - xf_frames).max(0.0) as u64;
        if mixer.frames_pushed.load(Ordering::SeqCst) >= start {
            self.finalize_pending();
        }
    }

    /// Automix (#121): computes the beat-matched plan (BPM of A and of B),
    /// sends the tempo_ratio to B's worker then promotes B.
    fn finalize_pending(&mut self) {
        if !self
            .pending_next
            .as_ref()
            .map(|p| p.ready.is_some())
            .unwrap_or(false)
        {
            return;
        }
        let Some(mut p) = self.pending_next.take() else {
            return;
        };
        let ready = p.ready.take().unwrap();
        let am = self.automix_on.load(Ordering::SeqCst);
        let mut xf_ms = if am {
            self.automix_max_ms.load(Ordering::SeqCst)
        } else {
            self.crossfade_ms.load(Ordering::SeqCst)
        };
        let mut tempo_ratio = 1.0f64;
        if am && xf_ms > 0 {
            let uri_a = self.pending_uri.clone().unwrap_or_default();
            let (ba, bb) = {
                let m = lock::lock(&self.bpm);
                (m.get(&uri_a).copied(), m.get(&p.uri).copied())
            };
            if let Some(a) = ba {
                let plan = crate::automix::plan_crossfade(a, bb.unwrap_or(a), xf_ms);
                tracing::debug!(
                    "engine: plan automix bpm_a={a:.1} bpm_b={:?} -> xf={} ms ratio={tempo_ratio:.4}",
                    bb,
                    plan.xf_ms,
                );
                xf_ms = plan.xf_ms;
                tempo_ratio = plan.tempo_ratio;
            }
        }
        let _ = p.worker.cmd_tx.send(WorkerCmd::SetTempoRatio(tempo_ratio));
        self.promote_pending(p, ready.spec, ready.meta, ready.duration, ready.cons, xf_ms);
    }

    /// Messages from the preloaded track's worker (B).
    fn handle_pending_msg(&mut self, msg: WorkerMsg) {
        match msg {
            WorkerMsg::Ready {
                spec,
                meta,
                duration,
                cons,
            } => {
                let Some(mut p) = self.pending_next.take() else {
                    return;
                };
                let cur = self.cur_spec;
                let am = self.automix_on.load(Ordering::SeqCst);
                let xf_ms = if am {
                    self.automix_max_ms.load(Ordering::SeqCst)
                } else {
                    self.crossfade_ms.load(Ordering::SeqCst)
                };
                let format_compat = cur
                    .map(|c| {
                        c.rate == spec.rate
                            && c.channels == spec.channels
                            && !c.is_dsd_dop
                            && !spec.is_dsd_dop
                    })
                    .unwrap_or(false);
                if !format_compat {
                    // Real format incompatibility: a retry would fail the
                    // same way every tick (~200 ms). Remember the URI so
                    // maybe_preload doesn't loop (#796).
                    self.preload_dropped_uri = Some(p.uri.clone());
                    p.worker.stop();
                    return;
                }
                if lock::read(&self.state).status != PlayStatus::Playing
                    || (xf_ms == 0 && !self.gapless.load(Ordering::SeqCst))
                {
                    // Dropped for a transient reason (pause, or no
                    // crossfade/gapless configured): NO guard, so
                    // maybe_preload can retry after resume and the gapless
                    // transition is preserved (#796). While paused,
                    // maybe_preload returns early on the status check, so
                    // this cannot loop.
                    p.worker.stop();
                    return;
                }
                if am && xf_ms > 0 {
                    // Automix (#121): the Ready is set aside while waiting for
                    // B's BPM; finalize_pending() will do the promotion
                    // (maybe_finalize_pending() as a timing guard).
                    p.ready = Some(Box::new(PendingReady {
                        spec,
                        meta,
                        duration,
                        cons,
                    }));
                    self.pending_next = Some(p);
                    return;
                }
                self.promote_pending(p, spec, meta, duration, cons, xf_ms);
            }
            WorkerMsg::Bpm(bpm) => {
                if let Some(p) = &self.pending_next
                    && let Some(b) = bpm
                {
                    lock::lock(&self.bpm).insert(p.uri.clone(), b);
                }
                if self
                    .pending_next
                    .as_ref()
                    .map(|p| p.ready.is_some())
                    .unwrap_or(false)
                {
                    self.finalize_pending();
                }
            }
            WorkerMsg::Seeked(_) => {}
            WorkerMsg::EndOfTrack | WorkerMsg::Error(_) => {
                if self
                    .pending_next
                    .as_ref()
                    .map(|p| p.ready.is_some())
                    .unwrap_or(false)
                {
                    // B ready but BPM not received: crossfade with what we know
                    self.finalize_pending();
                } else if let Some(p) = self.pending_next.take() {
                    // Preload failed before Ready: remember the URI so
                    // maybe_preload doesn't retry it every tick (#796).
                    // Assumed trade-off: a transient error (e.g. NAS timeout)
                    // is not retried until the track changes; retrying
                    // blindly was the 200 ms loop of #796.
                    self.preload_dropped_uri = Some(p.uri.clone());
                    p.worker.stop();
                }
            }
        }
    }

    /// Promotes the preloaded track B: starts the crossfade (`xf_ms`) towards it and
    /// updates the state. Called directly (outside automix) or via
    /// finalize_pending (automix #121, beat-matched plan known).
    fn promote_pending(
        &mut self,
        p: PendingNext,
        spec: OutputSpec,
        meta: Box<TrackMeta>,
        duration: Option<f64>,
        cons: Cons,
        xf_ms: u64,
    ) {
        self.preload_dropped_uri = None;
        {
            // starts the crossfade. NO generation bump here: the content
            // already buffered in the output ring (end of A) stays valid.
            // The mixer distinguishes A and B via gen_a/gen_b; it is the bump at
            // seek (or at the next start_track) that will purge the old chunks.
            let gen_cur = self.generation.load(Ordering::SeqCst);
            let gen_a = gen_cur;
            let gen_b = gen_cur;
            let rate = spec.rate.max(1);
            let xf_frames = ((xf_ms as f64 / 1000.0) * rate as f64) as usize;
            let dur_a = lock::read(&self.state).duration_secs;
            let start_at = ((dur_a * rate as f64).max(0.0) - xf_frames as f64).max(0.0) as u64;
            tracing::debug!(
                "engine: crossfade {xf_ms} ms vers #{} (start_at={start_at}, xf_frames={xf_frames})",
                p.index
            );
            if let Some(m) = &self.mixer {
                let _ = m.cmd_tx.send(MixerCmd::StartCrossfade {
                    cons_b: cons,
                    xf_frames,
                    channels: spec.channels as usize,
                    gen_a,
                    gen_b,
                    start_at,
                });
            }
            // promotion: B becomes the current track of the main worker,
            // A is stopped (the mixer drains what remains of A for the crossfade)
            if let Some(w) = self.worker.take() {
                w.stop();
            }
            self.worker = Some(p.worker);
            let uri = p.uri.clone();
            self.pending_uri = Some(uri.clone());
            let idx = p.index;
            let queued = lock::read(&self.state).queue.get(idx).cloned();
            let mut track =
                queued.unwrap_or_else(|| crate::track_meta::track_from_uri(&uri, &meta, duration));
            if track.duration_secs.is_none() {
                track.duration_secs = duration.or(meta.duration_secs);
            }
            if meta.format.is_some() {
                track.format = meta.format;
            }
            self.cur_spec = Some(spec);
            self.cur_rate.store(spec.rate as u64, Ordering::SeqCst);
            // the UI restarts at 0 on the new track (like Spotify at
            // crossfade start); the audio, for its part, stays continuous
            self.frames_out.store(0, Ordering::SeqCst);
            {
                let mut st = lock::write(&self.state);
                st.queue_index = Some(idx);
                st.current = Some(track);
                st.duration_secs = duration.unwrap_or(0.0);
                st.is_live = duration.is_none() && meta.duration_secs.is_none();
                st.stream_title = None;
                st.position_secs = 0.0;
                st.status = PlayStatus::Playing;
                // stream without tags (line-in #75, raw stream): the
                // decoder spec is authoritative for the format actually played
                st.current_format = meta
                    .format
                    .or_else(|| Some(crate::spec_format::spec_format(spec)));
            }
            // the promoted track becomes the current step of the shuffle
            // cycle (#838)
            self.sync_shuffle_cursor(idx);
            self.publish();
        }
    }

    fn run(mut self) {
        loop {
            match self.cmd_rx.recv_timeout(Duration::from_millis(200)) {
                Ok(cmd) => self.handle_command(cmd),
                Err(mpsc::RecvTimeoutError::Timeout) => {}
                Err(mpsc::RecvTimeoutError::Disconnected) => break,
            }
            let mut msgs: Vec<(bool, WorkerMsg)> = Vec::new();
            if let Some(w) = &self.worker {
                while let Ok(m) = w.msg_rx.try_recv() {
                    msgs.push((false, m));
                }
            }
            if let Some(p) = &self.pending_next {
                while let Ok(m) = p.worker.msg_rx.try_recv() {
                    msgs.push((true, m));
                }
            }
            for (pending, m) in msgs {
                if pending {
                    self.handle_pending_msg(m);
                } else {
                    self.handle_worker_msg(m);
                }
            }
            self.maybe_finalize_pending();
            // EndOfTrack pending: we transition only when the
            // output ring is actually drained (track played to the very end).
            if self.pending_eot {
                let drained = self
                    .mixer
                    .as_ref()
                    .map(|m| m.drained.load(Ordering::SeqCst))
                    .unwrap_or(true);
                if drained {
                    self.pending_eot = false;
                    self.advance_after_eot();
                }
            }
            self.maybe_recover_exclusive();
            self.watch_home_device();
            self.check_playback_stall();
            self.maybe_preload();
        }
    }
}

/// Public handle to the playback engine.
/// Cloneable: each clone shares the same engine (commands + state) —
/// used by the hardware workers (GPIO/IR, #43).
#[derive(Clone)]
pub struct PlayerEngine {
    cmd_tx: mpsc::Sender<Command>,
    state: Arc<RwLock<PlayerState>>,
    loudness_lookup: Arc<RwLock<Option<LoudnessLookup>>>,
    /// Estimated BPM per uri (automix #121), filled in by the workers.
    bpm: Arc<Mutex<HashMap<String, f64>>>,
    /// Real-time event channel (WebSocket).
    pub events: broadcast::Sender<WsEvent>,
    /// Channel of the "Play here" stream (PCM f32 to /ws/audio).
    pub browser_tx: broadcast::Sender<BrowserFrame>,
    browser_spec: Arc<RwLock<Option<(u32, u16)>>>,
    exclusive: Arc<AtomicBool>,
    /// Last probed CamillaDSP status (#82) — exposed to the web layer.
    camilla_status: Arc<RwLock<CamillaStatus>>,
    /// true = DSP delegated to CamillaDSP (internal EQ/loudness short-circuited).
    dsp_external: Arc<AtomicBool>,
    dac_shared: Arc<AtomicBool>,
    /// Shuffle cycle order (#838), shared with the engine thread.
    /// Lock ordering: `state` first, `shuffle_order` inside its critical
    /// section (#838 iter 3) — see the `Engine` field doc.
    shuffle_order: Arc<RwLock<Option<shuffle::ShuffleOrder>>>,
}

impl PlayerEngine {
    /// Releases the DAC on every stop while another program (Spotify Connect)
    /// also plays on it.
    pub fn set_dac_shared(&self, on: bool) {
        self.dac_shared.store(on, Ordering::SeqCst);
        // already stopped: the DAC is still held open, release it now
        if on && lock::read(&self.state).status == PlayStatus::Stopped {
            self.stop();
        }
    }

    /// Starts the engine (dedicated thread + position clock).
    pub fn start(
        sources: Arc<SourcesManager>,
        device: Option<String>,
        initial_volume: u8,
        exclusive: bool,
    ) -> Arc<Self> {
        let (cmd_tx, cmd_rx) = mpsc::channel();
        let (events, _) = broadcast::channel::<WsEvent>(256);
        let state = Arc::new(RwLock::new(PlayerState::default()));
        lock::write(&state).volume = initial_volume.min(100);
        lock::write(&state).audio_device = device.clone();
        let volume = Arc::new(AtomicU8::new(initial_volume.min(100)));
        let max_volume = Arc::new(AtomicU8::new(100));
        let curve = Arc::new(AtomicU8::new(0)); // logarithmic by default
        let vol_mode = Arc::new(AtomicU8::new(0)); // software by default
        let muted = Arc::new(AtomicBool::new(false));
        let frames_out = Arc::new(AtomicU64::new(0));
        let generation = Arc::new(AtomicU64::new(0));
        let cur_rate = Arc::new(AtomicU64::new(44100));
        let (browser_tx, _) = broadcast::channel::<BrowserFrame>(128);
        let out_mode = Arc::new(AtomicU8::new(0));
        let exclusive = Arc::new(AtomicBool::new(exclusive));
        let browser_spec = Arc::new(RwLock::new(None::<(u32, u16)>));
        let eq = Arc::new(RwLock::new(EqConfig::default()));
        let karaoke = Arc::new(RwLock::new(KaraokeCfg::default()));
        let crossfade_ms = Arc::new(AtomicU64::new(0));
        let gapless = Arc::new(AtomicBool::new(true));
        let loudness_lookup: Arc<RwLock<Option<LoudnessLookup>>> = Arc::new(RwLock::new(None));
        let bpm: Arc<Mutex<HashMap<String, f64>>> = Arc::new(Mutex::new(HashMap::new()));
        let camilla_status: Arc<RwLock<CamillaStatus>> =
            Arc::new(RwLock::new(CamillaStatus::default()));
        let dsp_external = Arc::new(AtomicBool::new(false));
        let dac_shared = Arc::new(AtomicBool::new(false));
        let shuffle_order = Arc::new(RwLock::new(None::<shuffle::ShuffleOrder>));

        // position clock: 2x / second
        {
            let state = state.clone();
            let frames_out = frames_out.clone();
            let cur_rate = cur_rate.clone();
            let events = events.clone();
            std::thread::spawn(move || {
                loop {
                    std::thread::sleep(Duration::from_millis(500));
                    let rate = cur_rate.load(Ordering::SeqCst).max(1) as f64;
                    let pos = frames_out.load(Ordering::SeqCst) as f64 / rate;
                    let mut publish = false;
                    {
                        let mut st = lock::write(&state);
                        if st.status == PlayStatus::Playing {
                            st.position_secs = pos;
                            publish = true;
                        }
                    }
                    if publish {
                        let st = lock::read(&state).clone();
                        let _ = events.send(WsEvent::state(&st));
                    }
                }
            });
        }

        let engine = Engine {
            sources,
            cmd_rx,
            state: state.clone(),
            events: events.clone(),
            volume,
            max_volume,
            curve,
            vol_mode,
            muted,
            frames_out,
            generation,
            cur_rate,
            exclusive: exclusive.clone(),
            output: None,
            device_name: device.clone(),
            exclusive_recover_at: None,
            stall: crate::stall::StallWatchdog::new(std::time::Instant::now()),
            out_mode: out_mode.clone(),
            browser_tx: browser_tx.clone(),
            browser_spec: browser_spec.clone(),
            eq,
            karaoke,
            worker: None,
            mixer: None,
            pending_next: None,
            pending_eot: false,
            cur_spec: None,
            pending_uri: None,
            seek_after_ready: None,
            crossfade_ms,
            automix_on: Arc::new(AtomicBool::new(false)),
            automix_max_ms: Arc::new(AtomicU64::new(8_000)),
            bpm: bpm.clone(),
            error_streak: Vec::new(),
            preload_dropped_uri: None,
            gapless,
            loudness_lookup: loudness_lookup.clone(),
            camilla: CamillaSettings::default(),
            camilla_status: camilla_status.clone(),
            dsp_external: dsp_external.clone(),
            home_device: device,
            device_watch: DeviceWatch::default(),
            dac_shared: dac_shared.clone(),
            home_is_back: false,
            playback: PlaybackSettings::default(),
            dsd_pcm_fallback: false,
            rng: shuffle::XorShift(
                0x9E3779B97F4A7C15
                    ^ std::time::SystemTime::now()
                        .duration_since(std::time::UNIX_EPOCH)
                        .map(|d| d.as_nanos() as u64)
                        .unwrap_or(1),
            ),
            shuffle_order: shuffle_order.clone(),
        };
        std::thread::spawn(move || engine.run());

        Arc::new(PlayerEngine {
            cmd_tx,
            state,
            events,
            browser_tx,
            browser_spec,
            exclusive,
            loudness_lookup,
            bpm,
            camilla_status,
            dsp_external,
            dac_shared,
            shuffle_order,
        })
    }

    /// Installs the loudness gain lookup (uri -> linear gain); called by
    /// the web layer which knows the library and the settings (#37).
    pub fn set_loudness_lookup(&self, f: Option<LoudnessLookup>) {
        *lock::write(&self.loudness_lookup) = f;
    }

    /// Loudness gain (linear) of the given URI's stream, if measured and enabled (#77).
    pub fn loudness_gain(&self, uri: &str) -> Option<f32> {
        let lk = lock::read(&self.loudness_lookup);
        lk.as_ref().and_then(|f| f(uri))
    }

    /// Estimated BPM of the track (worker's on-board analysis, automix #121).
    pub fn bpm_of(&self, uri: &str) -> Option<f64> {
        lock::lock(&self.bpm).get(uri).copied()
    }

    fn send(&self, cmd: Command) {
        let _ = self.cmd_tx.send(cmd);
    }

    pub fn state(&self) -> PlayerState {
        let mut st = lock::read(&self.state).clone();
        // On a live stream, we inject the current ICY title (StreamTitle) read
        // from the radio registry, updated in the background by the stream.
        if st.is_live
            && let Some(c) = &st.current
        {
            st.stream_title = auris_sources::radio_title(&c.uri);
        }
        st
    }
    pub fn play_uri(&self, uri: impl Into<String>) {
        self.send(Command::PlayUri(uri.into()));
    }
    pub fn play_queue(&self, tracks: Vec<Track>, index: usize) {
        self.send(Command::PlayQueue(tracks, index));
    }
    pub fn enqueue(&self, t: Track) {
        // synchronous state update (like set_volume): the POST /api/queue/append
        // returns an up-to-date state without waiting for the engine thread to process the
        // command (otherwise the response may miss the just-added tracks).
        // Lock ordering: state → shuffle_order (#838 iter 3): the cycle
        // adjustment happens inside the state critical section so an
        // interleaved engine-thread removal cannot corrupt the permutation.
        {
            let mut st = lock::write(&self.state);
            st.queue.push(t.clone());
            let new_idx = st.queue.len() - 1;
            // the shuffle cycle takes the new track, unheard (#838)
            if let Some(o) = lock::write(&self.shuffle_order).as_mut() {
                o.on_append(new_idx, st.queue_index);
            }
        }
        self.send(Command::Enqueue(Box::new(t)));
    }
    /// "Play next": inserts the tracks right after the current track.
    pub fn enqueue_next(&self, tracks: Vec<Track>) {
        // synchronous state update (like enqueue): a caller reading
        // state().queue right after (e.g. POST /api/queue/add-next) must see
        // the tracks without waiting for the engine thread to process the
        // command, otherwise the HTTP response races the engine thread.
        // Lock ordering: state → shuffle_order (#838 iter 3), same reason as
        // enqueue.
        if !tracks.is_empty() {
            let (pos, n) = {
                let mut st = lock::write(&self.state);
                // insertion right after the current track (start if nothing is playing)
                let pos = st
                    .queue_index
                    .map(|i| (i + 1).min(st.queue.len()))
                    .unwrap_or(0);
                let n = tracks.len();
                st.queue.splice(pos..pos, tracks);
                // the shuffle cycle shifts and takes the new tracks, unheard (#838)
                if let Some(o) = lock::write(&self.shuffle_order).as_mut() {
                    o.on_insert(pos, n, st.queue_index);
                }
                (pos, n)
            };
            tracing::debug!("engine: {n} piste(s) inseree(s) en position {pos}");
        }
        self.send(Command::EnqueueNext);
    }
    pub fn pause(&self) {
        self.send(Command::Pause);
    }
    pub fn resume(&self) {
        self.send(Command::Resume);
    }
    /// Puts back a saved queue, paused at its position (#837).
    pub fn restore_queue(&self, saved: crate::queue_store::SavedQueue) {
        // synchronous (like enqueue): whoever reads the state next sees it.
        // Lock ordering: state → shuffle_order (#838 iter 3).
        {
            let mut st = lock::write(&self.state);
            let order = saved.apply_to(&mut st);
            *lock::write(&self.shuffle_order) = order;
        }
        self.send(Command::QueueRestored);
    }
    /// Persisted form of the shuffle cycle order (#838), for queue.json.
    pub(crate) fn shuffle_order_parts(&self) -> Option<(Vec<usize>, usize)> {
        lock::read(&self.shuffle_order).as_ref().map(|o| o.parts())
    }
    pub fn stop(&self) {
        self.send(Command::Stop);
    }
    pub fn next(&self) {
        self.send(Command::Next);
    }
    pub fn prev(&self) {
        self.send(Command::Prev);
    }
    pub fn seek(&self, secs: f64) {
        self.send(Command::Seek(secs));
    }
    /// Applies the playback settings (max volume, curve, bit-perfect mode) hot.
    pub fn apply_playback(&self, p: &PlaybackSettings) {
        self.send(Command::ApplyPlayback(Box::new(p.clone())));
    }

    /// Applies the CamillaDSP bridge settings (#82) to the engine (probe +
    /// output routing, blocking ~3 s max if the instance does not respond).
    pub fn apply_camilla(&self, c: &CamillaSettings) {
        self.send(Command::ApplyCamilla(Box::new(c.clone())));
    }

    /// Last CamillaDSP status probed by the engine (#82).
    pub fn camilla_status(&self) -> CamillaStatus {
        lock::read(&self.camilla_status).clone()
    }

    /// true = DSP processing is delegated to CamillaDSP (#82).
    pub fn dsp_external(&self) -> bool {
        self.dsp_external.load(Ordering::SeqCst)
    }

    pub fn set_volume(&self, v: u8) {
        // synchronous state update: the POST /api/player/volume returns the up-to-date state
        lock::write(&self.state).volume = v.min(100);
        self.send(Command::SetVolume(v));
    }
    pub fn set_muted(&self, m: bool) {
        lock::write(&self.state).muted = m;
        self.send(Command::SetMuted(m));
    }
    pub fn set_repeat(&self, r: RepeatMode) {
        lock::write(&self.state).repeat = r;
        self.send(Command::SetRepeat(r));
    }
    pub fn set_shuffle(&self, s: bool) {
        lock::write(&self.state).shuffle = s;
        self.send(Command::SetShuffle(s));
    }
    pub fn clear_queue(&self) {
        self.send(Command::ClearQueue);
    }
    /// Replaces the queue after the current track (Flow #120).
    pub fn replace_upcoming(&self, tracks: Vec<Track>) {
        self.send(Command::ReplaceUpcoming(tracks));
    }
    pub fn remove_queue_item(&self, i: usize) {
        self.send(Command::RemoveQueueItem(i));
    }
    /// Moves the track `from` to position `to` in the queue.
    pub fn move_queue_item(&self, from: usize, to: usize) {
        self.send(Command::MoveQueueItem { from, to });
    }
    /// Plays the track at index `idx` of the queue.
    pub fn play_queue_index(&self, idx: usize) {
        self.send(Command::PlayQueueIndex(idx));
    }
    pub fn select_device(&self, name: Option<String>) {
        self.send(Command::SelectDevice(name));
    }
    /// Enables/disables exclusive WASAPI mode (Windows, bit-perfect).
    pub fn set_exclusive(&self, on: bool) {
        self.send(Command::SetExclusive(on));
    }
    pub fn exclusive_enabled(&self) -> bool {
        self.exclusive.load(Ordering::SeqCst)
    }
    /// Switches the active output: local DAC or browser ("Play here").
    pub fn set_output_mode(&self, m: OutputMode) {
        lock::write(&self.state).output_mode = m;
        self.send(Command::SetOutputMode(m));
    }
    /// Switches the output to a Chromecast named `name` (#28); `None` keeps the
    /// persisted `cast:` device label.
    pub fn set_cast_output(&self, name: Option<String>) {
        {
            let mut st = lock::write(&self.state);
            if let Some(n) = &name {
                st.audio_device = Some(format!("cast:{n}"));
            }
            // synchronous like set_output_mode: the API returns engine.state()
            // right after this call, the engine task applies the command later
            st.output_mode = OutputMode::Cast;
        }
        self.send(Command::SetCastOutput(name));
    }
    /// Spec of the current browser stream (rate, channels), if a track is playing.
    pub fn browser_spec(&self) -> Option<(u32, u16)> {
        *lock::read(&self.browser_spec)
    }
}

#[cfg(test)]
#[path = "engine_tests.rs"]
mod tests;

#[cfg(test)]
#[path = "engine_poison_tests.rs"]
mod poison_tests;
