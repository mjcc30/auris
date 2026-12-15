//! Playback engine: queue, commands, per-track decode worker,
//! bridge to the cpal output via a ring buffer, and position clock.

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
use crate::eq::{EqBandParams, EqConfig};
use crate::karaoke::KaraokeCfg;
use crate::mixer::{MixerCmd, MixerHandle, spawn_mixer};
use crate::output::{AudioOutput, Cons, Prod, make_ring};
use crate::queue;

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

impl WorkerHandle {
    fn stop(mut self) {
        let _ = self.cmd_tx.send(WorkerCmd::Stop);
        if let Some(j) = self.join.take() {
            let _ = j.join();
        }
    }
}

/// Light pseudo-random generator (xorshift64), avoids a rand dependency.
struct XorShift(u64);
impl XorShift {
    fn next(&mut self) -> u64 {
        let mut x = self.0;
        x ^= x << 13;
        x ^= x >> 7;
        x ^= x << 17;
        self.0 = x;
        x
    }
}

fn track_from_uri(uri: &str, meta: &TrackMeta, duration: Option<f64>) -> Track {
    let source_id = auris_sources::parse_src_uri(uri)
        .map(|(id, _)| id)
        .unwrap_or_else(|| "http".to_string());
    let mut t = Track::new(uri.to_string(), source_id);
    if let Some(v) = &meta.title {
        t.title = v.clone();
    }
    if let Some(v) = &meta.artist {
        t.artist = v.clone();
    }
    if let Some(v) = &meta.album {
        t.album = v.clone();
    }
    if let Some(v) = &meta.album_artist {
        t.album_artist = v.clone();
    } else {
        t.album_artist = t.artist.clone();
    }
    t.track_number = meta.track_number;
    t.disc_number = meta.disc_number;
    t.year = meta.year;
    t.genre = meta.genre.clone();
    t.duration_secs = duration.or(meta.duration_secs);
    t.format = meta.format;
    t.has_cover = meta.has_cover;
    t.composer = meta.composer.clone();
    t.producer = meta.producer.clone();
    t.label = meta.label.clone();
    t.publisher = meta.publisher.clone();
    t.isrc = meta.isrc.clone();
    t.copyright = meta.copyright.clone();
    t.lyrics = meta.lyrics.clone();
    t.mb_track_id = meta.mb_track_id.clone();
    t.finalize_keys();
    t
}

/// Converts an output spec into [`auris_core::AudioFormat`] (for streams
/// without metadata, e.g. line-in capture #75).
fn spec_format(spec: crate::decoder::OutputSpec) -> auris_core::AudioFormat {
    if spec.is_dsd_dop {
        auris_core::AudioFormat::Dsd {
            sample_rate: spec.rate,
            channels: spec.channels,
        }
    } else {
        auris_core::AudioFormat::Pcm {
            sample_rate: spec.rate,
            bits: spec.bits,
            channels: spec.channels,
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
        // Progressive Archive download, if any (#663): read before the decoder takes the reader.
        let download = auris_sources::stream_progress::probe_of(reader.as_ref());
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
        // A remote stream slower than real time would underrun (skips): wait
        // until the rest of the download can arrive in time (#663).
        if let (Some(probe), Some(secs), false) = (download, decoder.duration_secs(), prefetch) {
            let alive = auris_sources::stream_progress::wait_for_safe_start(
                &probe,
                secs,
                Duration::from_millis(100),
                || match cmd_rx.try_recv() {
                    Ok(cmd) => {
                        apply_carried_cmd(cmd, decoder.as_mut(), &msg_tx, &mut gain, &mut automix)
                    }
                    Err(mpsc::TryRecvError::Empty) => true,
                    Err(mpsc::TryRecvError::Disconnected) => false,
                },
            );
            if !alive {
                return;
            }
        }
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
    /// Anti-stall watchdog: last output sample and its timestamp.
    last_frames: u64,
    last_frames_at: std::time::Instant,
    stall_warned: bool,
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
    /// Device active before the CamillaDSP delegation (fallback).
    home_device: Option<String>,
    /// Last playback settings received (to reapply the EQ on fallback).
    playback: PlaybackSettings,
    rng: XorShift,
}

impl Engine {
    fn publish(&self) {
        let st = self.state.read().unwrap().clone();
        let _ = self.events.send(WsEvent::state(&st));
    }

    fn publish_msg(&self, kind: &str, msg: &str) {
        let _ = self.events.send(WsEvent::message(kind, msg));
    }

    fn set_status(&self, status: PlayStatus) {
        self.state.write().unwrap().status = status;
    }

    fn start_track(&mut self, uri: String, seek_after: Option<f64>) {
        self.generation.fetch_add(1, Ordering::SeqCst);
        self.frames_out.store(0, Ordering::SeqCst);
        self.seek_after_ready = seek_after;
        self.pending_uri = Some(uri.clone());
        self.pending_eot = false;
        {
            let mut st = self.state.write().unwrap();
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
        let gain = self
            .loudness_lookup
            .read()
            .unwrap()
            .as_ref()
            .and_then(|f| f(&uri))
            .unwrap_or(1.0);
        let (msg_rx, cmd_tx, join) =
            spawn_worker(self.sources.clone(), uri, self.generation.clone(), false);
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
        if let Some(p) = self.pending_next.take() {
            p.worker.stop();
        }
        if let Some(m) = self.mixer.take() {
            m.stop();
        }
        if let Some(w) = self.worker.take() {
            w.stop();
        }
        if let Some(o) = &mut self.output {
            o.stop();
        }
        self.generation.fetch_add(1, Ordering::SeqCst);
        self.frames_out.store(0, Ordering::SeqCst);
        let mut st = self.state.write().unwrap();
        st.status = PlayStatus::Stopped;
        st.position_secs = 0.0;
        st.queue_index = None;
        st.is_live = false;
        st.stream_title = None;
        drop(st);
        self.publish();
    }

    /// If the exclusive WASAPI stream was invalidated (DAC unplugged or taken over,
    /// AUDCLNT_E_DEVICE_INVALIDATED), we rebuild the audio output and
    /// restart the current track at its position. Guard: one attempt max
    /// every 5 s so as not to spam if the device dies in a loop.
    fn maybe_recover_exclusive(&mut self) {
        let dead = self
            .output
            .as_ref()
            .map(|o| o.exclusive_dead())
            .unwrap_or(false);
        if !dead {
            return;
        }
        let now = std::time::Instant::now();
        if let Some(t) = self.exclusive_recover_at
            && now.duration_since(t) < Duration::from_secs(5)
        {
            return;
        }
        self.exclusive_recover_at = Some(now);
        let (status, pos, uri) = {
            let st = self.state.read().unwrap();
            (
                st.status,
                st.position_secs,
                st.current.as_ref().map(|t| t.uri.clone()),
            )
        };
        tracing::warn!("wasapi exclusif: flux invalidé — reconnexion du périphérique audio");
        self.output = None; // Drop -> Stop + join of the worker (already stopped)
        let want_exclusive = self.exclusive.load(Ordering::SeqCst);
        if self.out_mode.load(Ordering::SeqCst) == 1 {
            // "Play here": the browser is the output (DAC muted).
            self.output = Some(AudioOutput::browser_only(&self.remote_output_label()));
            self.publish_msg(
                "warning",
                "périphérique audio invalidé — lecture basculée sur « Jouer ici » (navigateur)",
            );
        } else {
            // We first retry the chosen device (maybe plugged back in),
            // then the OS default output.
            let mut rebuilt: Option<(AudioOutput, Option<String>)> = None;
            for name in [self.device_name.clone(), None] {
                if let Ok(mut o) = AudioOutput::new(name.as_deref()) {
                    o.set_exclusive(want_exclusive);
                    rebuilt = Some((o, name));
                    break;
                }
            }
            match rebuilt {
                Some((o, name)) => {
                    let def = o.name().to_string();
                    self.publish_msg(
                        "warning",
                        &format!("périphérique audio invalidé — reconnexion sur « {def} »"),
                    );
                    self.device_name = name.or(Some(def));
                    self.output = Some(o);
                }
                None => {
                    self.publish_msg(
                        "error",
                        "périphérique audio invalidé et aucune sortie disponible — lecture arrêtée",
                    );
                    self.stop_playback();
                    return;
                }
            }
        }
        if status == PlayStatus::Playing
            && let Some(uri) = uri
        {
            self.start_track(uri, Some(pos));
        }
    }

    /// Anti-stall watchdog: while playing (outside live streams), if no sample
    /// has come out for 15 s, the source or the decoder is stuck (NAS off,
    /// cable pulled, hanging network read...) — we warn the user instead
    /// of leaving the UI frozen on "playing" at 0:00. Network sources now
    /// have a timeout (see auris-sources): the error then propagates.
    fn check_playback_stall(&mut self) {
        let (status, is_live) = {
            let st = self.state.read().unwrap();
            (st.status, st.is_live)
        };
        let frames = self.frames_out.load(Ordering::SeqCst);
        let now = std::time::Instant::now();
        if status == PlayStatus::Playing && !is_live {
            if frames != self.last_frames {
                self.last_frames = frames;
                self.last_frames_at = now;
                self.stall_warned = false;
            } else if !self.stall_warned
                && now.duration_since(self.last_frames_at) > Duration::from_secs(15)
            {
                self.stall_warned = true;
                tracing::warn!(
                    "lecture bloquée: aucun échantillon depuis 15 s (source ou décodeur bloqué)"
                );
                self.publish_msg(
                    "warning",
                    "lecture bloquée — la source ne répond plus (NAS/réseau) ? Réessayez ou changez de piste.",
                );
            }
        } else {
            self.last_frames = frames;
            self.last_frames_at = now;
            self.stall_warned = false;
        }
    }

    fn play_queue_index(&mut self, idx: usize) {
        let uri = {
            let st = self.state.read().unwrap();
            st.queue.get(idx).map(|t| t.uri.clone())
        };
        if let Some(uri) = uri {
            self.state.write().unwrap().queue_index = Some(idx);
            self.start_track(uri, None);
            self.set_status(PlayStatus::Playing);
            self.publish();
        }
    }

    /// Transition after EndOfTrack actually consumed (output ring
    /// drained): repeat one, next track, or stop.
    fn advance_after_eot(&mut self) {
        // the track ended before B's preload was ready:
        // we drop the crossfade, normal transition
        if let Some(p) = self.pending_next.take() {
            p.worker.stop();
        }
        let repeat = self.state.read().unwrap().repeat;
        if repeat == RepeatMode::One {
            let uri = self
                .state
                .read()
                .unwrap()
                .current
                .as_ref()
                .map(|t| t.uri.clone());
            if let Some(uri) = uri {
                self.start_track(uri, Some(0.0));
            }
        } else if let Some(i) = self.next_index() {
            self.play_queue_index(i);
        } else {
            self.stop_playback();
        }
    }

    fn next_index(&mut self) -> Option<usize> {
        let (flags, n, index, shuffle, repeat, skip_ai) = {
            let st = self.state.read().unwrap();
            (
                st.queue
                    .iter()
                    .map(|t| t.ai_flag.unwrap_or(false))
                    .collect::<Vec<_>>(),
                st.queue.len(),
                st.queue_index,
                st.shuffle,
                st.repeat,
                self.playback.skip_ai,
            )
        };
        if skip_ai {
            queue::next_index_skip_ai(&flags, index, shuffle, repeat, self.rng.next())
        } else {
            queue::next_index(n, index, shuffle, repeat, self.rng.next())
        }
    }

    fn prev_index(&mut self) -> Option<usize> {
        let (n, index, position_secs, shuffle, repeat) = {
            let st = self.state.read().unwrap();
            (
                st.queue.len(),
                st.queue_index,
                st.position_secs,
                st.shuffle,
                st.repeat,
            )
        };
        queue::prev_index(n, index, position_secs, shuffle, repeat, self.rng.next())
    }

    fn handle_command(&mut self, cmd: Command) {
        match cmd {
            Command::PlayUri(uri) => {
                let t = track_from_uri(&uri, &TrackMeta::default(), None);
                {
                    let mut st = self.state.write().unwrap();
                    st.queue = vec![t];
                    st.queue_index = Some(0);
                }
                self.start_track(uri, None);
                self.set_status(PlayStatus::Playing);
                self.publish();
            }
            Command::PlayQueue(tracks, idx) => {
                {
                    let mut st = self.state.write().unwrap();
                    st.queue = tracks;
                    st.queue_index = Some(idx.min(st.queue.len().saturating_sub(1)));
                }
                self.play_queue_index(idx);
            }
            Command::PlayQueueIndex(idx) => {
                self.play_queue_index(idx);
            }
            Command::Enqueue(_t) => {
                // the state is already updated synchronously by PlayerEngine::enqueue;
                // we only publish the WebSocket event.
                let q = self.state.read().unwrap().queue.clone();
                let _ = self.events.send(WsEvent::queue(&q));
            }
            Command::EnqueueNext => {
                // the state is already updated synchronously by
                // PlayerEngine::enqueue_next; we only publish the WebSocket event.
                let q = self.state.read().unwrap().queue.clone();
                let _ = self.events.send(WsEvent::queue(&q));
            }
            Command::Pause => {
                if let Some(o) = &mut self.output {
                    o.pause();
                }
                self.set_status(PlayStatus::Paused);
                self.publish();
            }
            Command::Resume => {
                if let Some(o) = &mut self.output {
                    o.resume();
                }
                self.set_status(PlayStatus::Playing);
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
                if self.state.read().unwrap().is_live {
                    return;
                }
                let dur = self.state.read().unwrap().duration_secs;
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
                self.state.write().unwrap().position_secs = secs;
                self.publish();
            }
            Command::SetVolume(v) => {
                let max = self.max_volume.load(Ordering::SeqCst).max(1);
                let v = v.min(max);
                self.volume.store(v, Ordering::SeqCst);
                self.state.write().unwrap().volume = v;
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
                let mut st = self.state.write().unwrap();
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
                    let mut k = self.karaoke.write().unwrap();
                    k.enabled = p.karaoke && !dsp_ext;
                    k.intensity = p.karaoke_intensity;
                }
                {
                    let mut eq = self.eq.write().unwrap();
                    eq.enabled = p.eq.enabled && !dsp_ext;
                    eq.bands =
                        p.eq.bands
                            .iter()
                            .map(|b| EqBandParams {
                                freq_hz: b.freq_hz,
                                gain_db: b.gain_db,
                            })
                            .collect();
                    eq.version += 1;
                }
                self.publish();
            }
            Command::ApplyCamilla(c) => {
                self.apply_camilla(*c);
                self.publish();
            }
            Command::SetMuted(m) => {
                self.muted.store(m, Ordering::SeqCst);
                self.state.write().unwrap().muted = m;
                self.publish();
            }
            Command::SetRepeat(r) => {
                self.state.write().unwrap().repeat = r;
                self.publish();
            }
            Command::SetShuffle(s) => {
                self.state.write().unwrap().shuffle = s;
                self.publish();
            }
            Command::ClearQueue => {
                self.stop_playback();
                self.state.write().unwrap().queue.clear();
                let q = self.state.read().unwrap().queue.clone();
                let _ = self.events.send(WsEvent::queue(&q));
            }
            Command::ReplaceUpcoming(tracks) => {
                let mut st = self.state.write().unwrap();
                match st.queue_index {
                    Some(idx) if idx < st.queue.len() => {
                        let head: Vec<Track> = st.queue[..=idx].to_vec();
                        st.queue = head.into_iter().chain(tracks).collect();
                    }
                    _ => {
                        st.queue = tracks;
                        st.queue_index = Some(0);
                    }
                }
                let q = st.queue.clone();
                drop(st);
                let _ = self.events.send(WsEvent::queue(&q));
            }
            Command::RemoveQueueItem(i) => {
                let mut st = self.state.write().unwrap();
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
                drop(st);
                let q = self.state.read().unwrap().queue.clone();
                let _ = self.events.send(WsEvent::queue(&q));
                self.publish();
            }
            Command::MoveQueueItem { from, to } => {
                let mut st = self.state.write().unwrap();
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
                }
                drop(st);
                let q = self.state.read().unwrap().queue.clone();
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
                self.state.write().unwrap().output_mode = m;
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
                let pos = self.state.read().unwrap().position_secs;
                let uri = self
                    .state
                    .read()
                    .unwrap()
                    .current
                    .as_ref()
                    .map(|t| t.uri.clone());
                {
                    let mut st = self.state.write().unwrap();
                    st.output_mode = OutputMode::Cast;
                    st.audio_device = label.clone();
                }
                self.device_name = label;
                let out = AudioOutput::browser_only(&self.remote_output_label());
                if let Some(uri) = uri {
                    if self.state.read().unwrap().status != PlayStatus::Stopped {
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
        let st = self.state.read().unwrap();
        if st.output_mode == OutputMode::Cast {
            st.audio_device
                .clone()
                .filter(|d| d.starts_with("cast:"))
                .unwrap_or_else(|| "Cast".to_string())
        } else {
            "Navigateur (Jouer ici)".to_string()
        }
    }

    /// Adopts a new audio output: remembers the device, switches to
    /// local mode, and replays the current track at its position (hot DAC
    /// change, like SelectDevice).
    fn adopt_output(&mut self, mut out: AudioOutput, requested: Option<String>) {
        out.set_exclusive(self.exclusive.load(Ordering::SeqCst));
        let pos = self.state.read().unwrap().position_secs;
        let uri = self
            .state
            .read()
            .unwrap()
            .current
            .as_ref()
            .map(|t| t.uri.clone());
        self.device_name = requested.or_else(|| Some(out.name().to_string()));
        {
            let mut st = self.state.write().unwrap();
            st.audio_device = self.device_name.clone();
            // Choosing a DAC = play on it locally, even if
            // the "Play here" mode was active.
            st.output_mode = OutputMode::Local;
        }
        self.out_mode.store(0, Ordering::SeqCst);
        if let Some(uri) = uri {
            if self.state.read().unwrap().status != PlayStatus::Stopped {
                self.output = Some(out);
                self.start_track(uri, Some(pos));
            } else {
                self.output = Some(out);
            }
        } else {
            self.output = Some(out);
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
            self.karaoke.write().unwrap().enabled = self.playback.karaoke && !dsp_ext;
            let mut eq = self.eq.write().unwrap();
            eq.enabled = self.playback.eq.enabled;
            eq.bands = self
                .playback
                .eq
                .bands
                .iter()
                .map(|b| EqBandParams {
                    freq_hz: b.freq_hz,
                    gain_db: b.gain_db,
                })
                .collect();
            eq.version += 1;
        }
        self.camilla = c;
        status.reachable = reachable;
        *self.camilla_status.write().unwrap() = status;
    }

    /// Fallback to the internal DSP: local DSP reactivated, "home" output.
    fn fallback_internal(&mut self, status: &mut CamillaStatus) {
        self.dsp_external.store(false, Ordering::SeqCst);
        self.karaoke.write().unwrap().enabled = self.playback.karaoke;
        if let Ok(o) = AudioOutput::new(self.home_device.as_deref()) {
            self.adopt_output(o, self.home_device.clone());
        }
        let mut eq = self.eq.write().unwrap();
        eq.enabled = self.playback.eq.enabled;
        eq.version += 1;
        drop(eq);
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
                    let st = self.state.read().unwrap();
                    st.queue_index
                        .and_then(|i| st.queue.get(i))
                        .filter(|t| t.uri == uri)
                        .cloned()
                };
                let mut track = queued.unwrap_or_else(|| track_from_uri(&uri, &meta, duration));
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
                        let mut st = self.state.write().unwrap();
                        st.status = PlayStatus::Stopped;
                        st.position_secs = 0.0;
                    }
                    self.publish();
                    return;
                }
                let out = self.output.as_mut().unwrap();
                self.cur_spec = Some(spec);
                self.cur_rate.store(spec.rate as u64, Ordering::SeqCst);
                *self.browser_spec.write().unwrap() = Some((spec.rate, u16::from(spec.channels)));
                let _ = self.browser_tx.send(BrowserFrame::Spec {
                    rate: spec.rate,
                    channels: u16::from(spec.channels),
                });
                {
                    let mut st = self.state.write().unwrap();
                    st.current = Some(track);
                    st.duration_secs = duration.unwrap_or(0.0);
                    // unknown duration = live stream (webradio): infinite playback
                    st.is_live = duration.is_none() && meta.duration_secs.is_none();
                    st.stream_title = None;
                    st.position_secs = 0.0;
                    st.status = PlayStatus::Playing;
                    // stream without tags (line-in #75, raw stream): the
                    // decoder spec is authoritative for the format actually played
                    st.current_format = meta.format.or_else(|| Some(spec_format(spec)));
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
                    self.state.write().unwrap().position_secs = s;
                }
                self.publish();
            }
            WorkerMsg::Seeked(secs) => {
                let rate = self.cur_rate.load(Ordering::SeqCst).max(1);
                self.frames_out
                    .store((secs * rate as f64) as u64, Ordering::SeqCst);
                self.state.write().unwrap().position_secs = secs;
                self.publish();
            }
            WorkerMsg::Bpm(bpm) => {
                if let Some(b) = bpm {
                    let uri = self.pending_uri.clone().unwrap_or_default();
                    tracing::debug!("engine: BPM {b:.1} pour {uri}");
                    self.bpm.lock().unwrap().insert(uri, b);
                }
            }
            WorkerMsg::EndOfTrack => {
                tracing::debug!(
                    "engine: EndOfTrack recu, frames_out={} pos={:.2} — attente drain anneau de sortie",
                    self.frames_out.load(Ordering::SeqCst),
                    self.state.read().unwrap().position_secs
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
        if self.state.read().unwrap().status != PlayStatus::Playing {
            return;
        }
        let Some(mixer) = &self.mixer else { return };
        let rate = self.cur_rate.load(Ordering::SeqCst).max(1);
        let dur = self.state.read().unwrap().duration_secs;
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
        let Some(idx) = self.next_index() else { return };
        let uri = self
            .state
            .read()
            .unwrap()
            .queue
            .get(idx)
            .map(|t| t.uri.clone());
        let Some(uri) = uri else { return };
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
        );
        let gain = self
            .loudness_lookup
            .read()
            .unwrap()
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
        let dur = self.state.read().unwrap().duration_secs;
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
                let m = self.bpm.lock().unwrap();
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
                let compat = cur
                    .map(|c| {
                        c.rate == spec.rate
                            && c.channels == spec.channels
                            && !c.is_dsd_dop
                            && !spec.is_dsd_dop
                    })
                    .unwrap_or(false)
                    && self.state.read().unwrap().status == PlayStatus::Playing;
                if !compat || (xf_ms == 0 && !self.gapless.load(Ordering::SeqCst)) {
                    // no crossfade possible: B is dropped, the transition
                    // will happen at A's EndOfTrack as before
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
                    self.bpm.lock().unwrap().insert(p.uri.clone(), b);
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
            let dur_a = self.state.read().unwrap().duration_secs;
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
            let queued = self.state.read().unwrap().queue.get(idx).cloned();
            let mut track = queued.unwrap_or_else(|| track_from_uri(&uri, &meta, duration));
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
                let mut st = self.state.write().unwrap();
                st.queue_index = Some(idx);
                st.current = Some(track);
                st.duration_secs = duration.unwrap_or(0.0);
                st.is_live = duration.is_none() && meta.duration_secs.is_none();
                st.stream_title = None;
                st.position_secs = 0.0;
                st.status = PlayStatus::Playing;
                // stream without tags (line-in #75, raw stream): the
                // decoder spec is authoritative for the format actually played
                st.current_format = meta.format.or_else(|| Some(spec_format(spec)));
            }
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
}

impl PlayerEngine {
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
        state.write().unwrap().volume = initial_volume.min(100);
        state.write().unwrap().audio_device = device.clone();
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
                        let mut st = state.write().unwrap();
                        if st.status == PlayStatus::Playing {
                            st.position_secs = pos;
                            publish = true;
                        }
                    }
                    if publish {
                        let st = state.read().unwrap().clone();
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
            device_name: device,
            exclusive_recover_at: None,
            last_frames: 0,
            last_frames_at: std::time::Instant::now(),
            stall_warned: false,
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
            gapless,
            loudness_lookup: loudness_lookup.clone(),
            camilla: CamillaSettings::default(),
            camilla_status: camilla_status.clone(),
            dsp_external: dsp_external.clone(),
            home_device: None,
            playback: PlaybackSettings::default(),
            rng: XorShift(
                0x9E3779B97F4A7C15
                    ^ std::time::SystemTime::now()
                        .duration_since(std::time::UNIX_EPOCH)
                        .map(|d| d.as_nanos() as u64)
                        .unwrap_or(1),
            ),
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
        })
    }

    /// Installs the loudness gain lookup (uri -> linear gain); called by
    /// the web layer which knows the library and the settings (#37).
    pub fn set_loudness_lookup(&self, f: Option<LoudnessLookup>) {
        *self.loudness_lookup.write().unwrap() = f;
    }

    /// Loudness gain (linear) of the given URI's stream, if measured and enabled (#77).
    pub fn loudness_gain(&self, uri: &str) -> Option<f32> {
        let lk = self.loudness_lookup.read().unwrap();
        lk.as_ref().and_then(|f| f(uri))
    }

    /// Estimated BPM of the track (worker's on-board analysis, automix #121).
    pub fn bpm_of(&self, uri: &str) -> Option<f64> {
        self.bpm.lock().unwrap().get(uri).copied()
    }

    fn send(&self, cmd: Command) {
        let _ = self.cmd_tx.send(cmd);
    }

    pub fn state(&self) -> PlayerState {
        let mut st = self.state.read().unwrap().clone();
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
        self.state.write().unwrap().queue.push(t.clone());
        self.send(Command::Enqueue(Box::new(t)));
    }
    /// "Play next": inserts the tracks right after the current track.
    pub fn enqueue_next(&self, tracks: Vec<Track>) {
        // synchronous state update (like enqueue): a caller reading
        // state().queue right after (e.g. POST /api/queue/add-next) must see
        // the tracks without waiting for the engine thread to process the
        // command, otherwise the HTTP response races the engine thread.
        if !tracks.is_empty() {
            let mut st = self.state.write().unwrap();
            // insertion right after the current track (start if nothing is playing)
            let pos = st
                .queue_index
                .map(|i| (i + 1).min(st.queue.len()))
                .unwrap_or(0);
            let n = tracks.len();
            st.queue.splice(pos..pos, tracks);
            drop(st);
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
        self.camilla_status.read().unwrap().clone()
    }

    /// true = DSP processing is delegated to CamillaDSP (#82).
    pub fn dsp_external(&self) -> bool {
        self.dsp_external.load(Ordering::SeqCst)
    }

    pub fn set_volume(&self, v: u8) {
        // synchronous state update: the POST /api/player/volume returns the up-to-date state
        self.state.write().unwrap().volume = v.min(100);
        self.send(Command::SetVolume(v));
    }
    pub fn set_muted(&self, m: bool) {
        self.state.write().unwrap().muted = m;
        self.send(Command::SetMuted(m));
    }
    pub fn set_repeat(&self, r: RepeatMode) {
        self.state.write().unwrap().repeat = r;
        self.send(Command::SetRepeat(r));
    }
    pub fn set_shuffle(&self, s: bool) {
        self.state.write().unwrap().shuffle = s;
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
        self.state.write().unwrap().output_mode = m;
        self.send(Command::SetOutputMode(m));
    }
    /// Switches the output to a Chromecast named `name` (#28); `None` keeps the
    /// persisted `cast:` device label.
    pub fn set_cast_output(&self, name: Option<String>) {
        {
            let mut st = self.state.write().unwrap();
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
        *self.browser_spec.read().unwrap()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ready_waits_until_archive_preroll_or_track_end() {
        let target = CHUNK_FRAMES * 2;
        assert!(!preroll_satisfied(target - 1, target, false));
        assert!(preroll_satisfied(target, target, false));
        assert!(preroll_satisfied(CHUNK_FRAMES, target, true));
    }

    #[test]
    fn preroll_buffers_two_seconds_of_played_archive_streams_only() {
        assert_eq!(preroll_frames(false, true, 44_100), 88_200);
        assert_eq!(
            preroll_frames(true, true, 44_100),
            0,
            "prefetch never waits"
        );
        assert_eq!(
            preroll_frames(false, false, 44_100),
            0,
            "non-Archive source"
        );
        assert_eq!(preroll_frames(true, false, 44_100), 0);
        assert_eq!(preroll_frames(false, true, 768_000), 1_536_000);
    }

    fn ready_gate(tx: &mpsc::Sender<WorkerMsg>, preroll_frames: usize) -> ReadyGate {
        let (_prod, cons) = make_ring(2);
        ReadyGate {
            msg_tx: tx.clone(),
            spec: OutputSpec {
                rate: 48_000,
                channels: 2,
                bits: 24,
                is_dsd_dop: false,
            },
            duration: Some(12.5),
            preroll_frames,
            pending: Some((Box::default(), cons)),
        }
    }

    #[test]
    fn ready_gate_without_preroll_sends_ready_immediately_and_once() {
        let (tx, rx) = mpsc::channel();
        let mut gate = ready_gate(&tx, 0);

        assert!(gate.poll(0, false));
        match rx.try_recv() {
            Ok(WorkerMsg::Ready { spec, duration, .. }) => {
                assert_eq!(spec.rate, 48_000);
                assert_eq!(duration, Some(12.5));
            }
            _ => panic!("Ready expected"),
        }
        assert!(gate.poll(10, true));
        assert!(rx.try_recv().is_err(), "Ready is sent only once");
    }

    #[test]
    fn ready_gate_waits_for_the_preroll_or_the_end_of_the_track() {
        let (tx, rx) = mpsc::channel();
        let mut gate = ready_gate(&tx, 1_000);
        assert!(gate.poll(999, false));
        assert!(rx.try_recv().is_err(), "pre-roll not reached yet");
        assert!(gate.poll(1_000, false));
        assert!(matches!(rx.try_recv(), Ok(WorkerMsg::Ready { .. })));

        let mut short_track = ready_gate(&tx, 1_000);
        assert!(short_track.poll(10, true));
        assert!(matches!(rx.try_recv(), Ok(WorkerMsg::Ready { .. })));
    }

    /// Writes a short 16-bit mono PCM WAV (0.5 s at 8 kHz).
    fn write_short_wav(path: &std::path::Path) {
        let rate = 8_000u32;
        let frames = rate / 2;
        let data_len = frames * 2;
        let mut w = Vec::new();
        w.extend_from_slice(b"RIFF");
        w.extend_from_slice(&(36 + data_len).to_le_bytes());
        w.extend_from_slice(b"WAVEfmt ");
        w.extend_from_slice(&16u32.to_le_bytes());
        w.extend_from_slice(&1u16.to_le_bytes()); // PCM
        w.extend_from_slice(&1u16.to_le_bytes()); // mono
        w.extend_from_slice(&rate.to_le_bytes());
        w.extend_from_slice(&(rate * 2).to_le_bytes()); // byte rate
        w.extend_from_slice(&2u16.to_le_bytes()); // block align
        w.extend_from_slice(&16u16.to_le_bytes()); // bits
        w.extend_from_slice(b"data");
        w.extend_from_slice(&data_len.to_le_bytes());
        for i in 0..frames {
            w.extend_from_slice(&((i % 200) as i16 * 100).to_le_bytes());
        }
        std::fs::write(path, w).unwrap();
    }

    #[test]
    fn worker_announces_ready_then_decodes_a_local_track_to_the_end() {
        use ringbuf::traits::Consumer;

        let dir = std::env::temp_dir().join(format!("auris-worker-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        write_short_wav(&dir.join("a.wav"));
        let source = auris_core::Source::new_local("local", dir.to_str().unwrap());
        let uri = format!("src://{}/a.wav", source.id);
        let sources = Arc::new(SourcesManager::new(vec![source]).unwrap());

        let (msg_rx, cmd_tx, join) = spawn_worker(sources, uri, Arc::new(AtomicU64::new(0)), false);
        let mut cons = match msg_rx.recv_timeout(Duration::from_secs(10)) {
            Ok(WorkerMsg::Ready { spec, cons, .. }) => {
                assert_eq!(spec.rate, 8_000);
                cons
            }
            Ok(WorkerMsg::Error(e)) => panic!("worker error: {e}"),
            _ => panic!("Ready expected first"),
        };

        // Play the role of the audio callback: drain the ring until EndOfTrack.
        let deadline = std::time::Instant::now() + Duration::from_secs(10);
        loop {
            while cons.try_pop().is_some() {}
            match msg_rx.recv_timeout(Duration::from_millis(10)) {
                Ok(WorkerMsg::EndOfTrack) => break,
                Ok(WorkerMsg::Error(e)) => panic!("worker error: {e}"),
                Ok(_) => {}
                Err(mpsc::RecvTimeoutError::Timeout) => {
                    assert!(
                        std::time::Instant::now() < deadline,
                        "EndOfTrack never came"
                    );
                }
                Err(mpsc::RecvTimeoutError::Disconnected) => {
                    panic!("worker stopped before EndOfTrack")
                }
            }
        }
        drop(cmd_tx);
        join.join().unwrap();
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn ready_gate_releases_when_the_ring_fills_before_the_preroll() {
        let (tx, rx) = mpsc::channel();
        let (mut prod, cons) = make_ring(2);
        let mut gate = ReadyGate {
            msg_tx: tx.clone(),
            spec: OutputSpec {
                rate: 44_100,
                channels: 1,
                bits: 16,
                is_dsd_dop: false,
            },
            duration: None,
            preroll_frames: 1_000,
            pending: Some((Box::default(), cons)),
        };
        // Packet-sized chunks (10 frames): the ring is full long before the pre-roll.
        let ten_frames = || Chunk {
            generation: 0,
            data: crate::decoder::ChunkData::F32(vec![0.0; 10]),
        };
        assert!(prod.try_push(ten_frames()).is_ok());
        assert!(gate.before_push(&prod));
        assert!(rx.try_recv().is_err(), "ring not full yet: keep buffering");
        assert!(prod.try_push(ten_frames()).is_ok());

        // The next push would block forever while the consumer is held back.
        assert!(gate.before_push(&prod));
        assert!(matches!(rx.try_recv(), Ok(WorkerMsg::Ready { .. })));
    }

    #[test]
    fn ready_gate_reports_a_dropped_engine() {
        let (tx, rx) = mpsc::channel();
        drop(rx);
        assert!(!ready_gate(&tx, 0).poll(0, false));
        // Not due yet: nothing is sent, so the worker keeps decoding.
        assert!(ready_gate(&tx, 1_000).poll(0, false));
    }

    fn test_chunk() -> Chunk {
        Chunk {
            generation: 0,
            data: crate::decoder::ChunkData::F32(vec![0.0f32; 16]),
        }
    }

    #[test]
    fn push_blocking_carries_cmd_when_ring_full_561() {
        let (mut prod, _cons) = make_ring(2);
        let mut n = 0;
        while prod.try_push(test_chunk()).is_ok() {
            n += 1;
        }
        assert!(n >= 1, "ring should hold at least one chunk");
        // a Seek arriving while blocked must be carried, not swallowed
        let (tx, rx) = mpsc::channel();
        tx.send(WorkerCmd::Seek(42.5)).unwrap();
        let mut carried = None;
        assert!(push_blocking(&mut prod, test_chunk(), &rx, &mut carried));
        assert!(matches!(carried, Some(WorkerCmd::Seek(s)) if (s - 42.5).abs() < 1e-9));
        // a Stop arriving while blocked stops the worker
        let (tx2, rx2) = mpsc::channel();
        tx2.send(WorkerCmd::Stop).unwrap();
        let mut carried2 = None;
        assert!(!push_blocking(&mut prod, test_chunk(), &rx2, &mut carried2));
        assert!(carried2.is_none());
    }

    #[test]
    fn push_blocking_pushes_when_ring_not_full_561() {
        let (mut prod, _cons) = make_ring(4);
        let (_tx, rx) = mpsc::channel::<WorkerCmd>();
        let mut carried = None;
        assert!(push_blocking(&mut prod, test_chunk(), &rx, &mut carried));
        assert!(carried.is_none());
        assert_eq!(prod.occupied_len(), 1);
    }
}
