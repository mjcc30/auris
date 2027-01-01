//! Playback engine: queue, commands, per-track decode worker,
//! bridge to the cpal output via a ring buffer, and position clock.

mod transport;

use std::collections::HashMap;
use std::ops::Range;
use std::sync::atomic::{AtomicBool, AtomicU8, AtomicU32, AtomicU64, Ordering};
use std::sync::{Arc, Mutex, RwLock, mpsc};
use std::time::Duration;

use auris_core::{
    BrowserFrame, CamillaSettings, CamillaStatus, OutputMode, PlayStatus, PlaybackSettings,
    PlayerState, RepeatMode, ResolvedSource, Track, WsEvent, public_link,
};
use auris_sources::SourcesManager;
use tokio::sync::broadcast;

use crate::decoder::{OutputSpec, TrackMeta};
use crate::device_watch::{DeviceChange, DeviceWatch};
use crate::eq::EqConfig;
use crate::karaoke::KaraokeCfg;
use crate::lock;
use crate::mixer::{MixerCmd, MixerHandle};
use crate::output::AudioOutput;
use crate::shuffle;

mod camilla;
mod commands;
mod enqueue;
mod failure;
mod flush;
mod gapless;
mod handle;
mod output_device;
mod preload;
mod prepare;
mod queue_edit;
mod snapshot;
mod worker;
mod worker_events;

pub use handle::PlayerEngine;
pub use queue_edit::Reorder;
use snapshot::snapshot;
pub use worker::WorkerMsg;
use worker::*;

const RING_CHUNKS: usize = 96;
const CHUNK_FRAMES: usize = 8192;

/// Commands sent to the engine (dedicated thread).
#[derive(Debug)]
pub enum Command {
    PlayUri(String),
    PlayQueue(Vec<Track>, usize),
    /// Tracks were added to the queue.
    Enqueued,
    Pause,
    Resume,
    Stop,
    Next,
    Prev,
    Seek(f64),
    /// The volume, the mute or the repeat changed in the state: applies them
    /// and publishes.
    SettingChanged,
    SetShuffle(bool),
    ClearQueue,
    /// Replaces the queue AFTER the current track, keeping it (Flow #120).
    ReplaceUpcoming(Vec<Track>),
    RemoveQueueItems(Range<usize>),
    ReorderQueue(Reorder),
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
    /// Answers once the commands sent before it are done.
    Settled(tokio::sync::oneshot::Sender<()>),
}

/// Callback uri -> loudness normalization gain (None = no gain).
pub type LoudnessLookup = Arc<dyn Fn(&str) -> Option<f32> + Send + Sync>;

/// Callback spotify uri -> copy actually played (#833). Installed by the
/// web layer, which reads the match memory (chosen copy, then search
/// cache): plain reads, no network — cheap enough for the 500 ms clock.
pub type ResolvedLookup = Arc<dyn Fn(&str) -> Option<ResolvedSource> + Send + Sync>;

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
    /// Outputs asked for through the public handle, already in the state, whose
    /// command is still to come (#1113).
    outputs_asked: Arc<AtomicU32>,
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
    /// Length of the current track once stretched by automix, for a length of 1.
    tempo: f64,
    /// First track of the crossfade under way: its end is still being mixed.
    fading: Option<WorkerHandle>,
    /// Jumps sent to the worker of the current track and not done yet: until
    /// then, what it says of its end is about the old position.
    seeks_pending: u32,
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
    /// The current track reached `Ready` (it opened and decodes).
    opened: bool,
    /// Automatic skip over a failed track, due at that instant (#832).
    pending_skip: Option<std::time::Instant>,
    /// Background preparation of the next track's URI (#832).
    prepare_next: Option<prepare::PrepareHandle>,
    /// That of the track being opened, still running when it was opened, with
    /// its URI: cancelled once another track starts (#1170).
    prepare_opening: Option<(String, prepare::PrepareHandle)>,
    /// URI of the next track already prepared (or being prepared) for the
    /// current track: `maybe_prepare_next` does not recompute the next
    /// index every tick (#832).
    prepare_done_uri: Option<String>,
    /// Preloading of the next track (gapless).
    gapless: Arc<AtomicBool>,
    /// Loudness gain lookup per uri (R128 normalization, #37).
    loudness_lookup: Arc<RwLock<Option<LoudnessLookup>>>,
    /// Resolved copy of a playing Spotify track (#833), shared with the
    /// public handle.
    resolved_lookup: Arc<RwLock<Option<ResolvedLookup>>>,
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
    /// Tracks added while a new queue is still to come (#1112).
    late: Arc<Mutex<enqueue::Late>>,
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
        let st = snapshot(&self.state, &self.resolved_lookup);
        let _ = self.events.send(WsEvent::state(st));
    }

    fn publish_queue(&self) {
        let _ = self.events.send(WsEvent::Queue);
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
        self.seeks_pending = 0;
        self.tempo = 1.0;
        self.pending_uri = Some(uri.clone());
        self.pending_eot = false;
        self.preload_dropped_uri = None;
        self.opened = false;
        self.pending_skip = None;
        self.clear_prepare_for(&uri);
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
        self.stop_faded();
        if let Some(w) = self.worker.take() {
            w.stop();
        }
        let gain = lock::read(&self.loudness_lookup)
            .as_ref()
            .and_then(|f| f(&uri))
            .unwrap_or(1.0);
        let worker = spawn_worker(
            self.sources.clone(),
            uri,
            self.generation.load(Ordering::SeqCst),
            false,
            self.dsd_pcm(),
        );
        // DSP delegated to CamillaDSP (#82): no internal loudness gain (CamillaDSP handles the level)
        let gain = if self.dsp_external.load(Ordering::SeqCst) {
            1.0
        } else {
            gain
        };
        let _ = worker.cmd_tx.send(WorkerCmd::SetGain(gain));
        self.worker = Some(worker);
    }

    fn stop_playback(&mut self) {
        self.pending_eot = false;
        self.preload_dropped_uri = None;
        self.pending_skip = None;
        self.clear_prepare();
        if let Some(p) = self.pending_next.take() {
            p.worker.stop();
        }
        if let Some(m) = self.mixer.take() {
            m.stop();
        }
        self.stop_faded();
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
        if self.stall_suspected(std::time::Instant::now()) {
            tracing::warn!(
                "lecture bloquée: aucun échantillon depuis 15 s (source ou décodeur bloqué)"
            );
            self.publish_msg(
                "warning",
                "lecture bloquée — la source ne répond plus (NAS/réseau) ? Réessayez ou changez de piste.",
            );
        }
    }

    fn read_workers(&mut self) {
        let msgs: Vec<_> = self
            .worker
            .iter()
            .flat_map(|w| w.msg_rx.try_iter())
            .collect();
        for m in msgs {
            self.handle_worker_msg(m);
        }
        // one at a time: once queued, it speaks when it is the current track
        while let Some(p) = self.pending_next.as_ref().filter(|p| p.queued.is_none())
            && let Ok(m) = p.worker.msg_rx.try_recv()
        {
            self.handle_pending_msg(m);
        }
    }

    fn run(mut self) {
        loop {
            match self.cmd_rx.recv_timeout(self.tick()) {
                Ok(cmd) => self.run_command(cmd),
                Err(mpsc::RecvTimeoutError::Timeout) => {}
                Err(mpsc::RecvTimeoutError::Disconnected) => break,
            }
            self.read_workers();
            self.maybe_finalize_pending();
            self.follow_queued();
            self.release_faded();
            // EndOfTrack pending: we transition only when the
            // output ring is actually drained (track played to the very end).
            if self.must_advance() {
                self.pending_eot = false;
                self.advance_after_eot();
            }
            self.maybe_recover_exclusive();
            self.watch_home_device();
            self.maybe_skip(std::time::Instant::now());
            self.check_playback_stall();
            self.maybe_preload();
            self.maybe_prepare_next();
        }
    }
}

#[cfg(test)]
#[path = "engine_tests.rs"]
mod tests;

#[cfg(test)]
#[path = "engine_poison_tests.rs"]
mod poison_tests;
