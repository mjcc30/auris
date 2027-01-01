//! Public handle of the engine: starting it, sending it commands and reading
//! its state.

use std::collections::HashMap;
use std::sync::atomic::{AtomicBool, AtomicU8, AtomicU32, AtomicU64, Ordering};
use std::sync::{Arc, Mutex, RwLock, mpsc};
use std::time::Duration;

use auris_core::{
    BrowserFrame, CamillaSettings, CamillaStatus, OutputMode, PlayStatus, PlaybackSettings,
    PlayerState, RepeatMode, StopAfter, Track, VolumeMode, WsEvent,
};
use auris_sources::SourcesManager;
use tokio::sync::broadcast;

use super::enqueue::Late;
use super::snapshot::snapshot;
use super::{Command, Engine, LoudnessLookup, ResolvedLookup, lock};
use crate::device_watch::DeviceWatch;
use crate::eq::EqConfig;
use crate::karaoke::KaraokeCfg;
use crate::shuffle;

/// Public handle to the playback engine.
/// Cloneable: each clone shares the same engine (commands + state) —
/// used by the hardware workers (GPIO/IR, #43).
#[derive(Clone)]
pub struct PlayerEngine {
    cmd_tx: mpsc::Sender<Command>,
    pub(super) state: Arc<RwLock<PlayerState>>,
    pub(super) loudness_lookup: Arc<RwLock<Option<LoudnessLookup>>>,
    resolved_lookup: Arc<RwLock<Option<ResolvedLookup>>>,
    /// Estimated BPM per uri (automix #121), filled in by the workers.
    pub(super) bpm: Arc<Mutex<HashMap<String, f64>>>,
    /// Real-time event channel (WebSocket).
    pub events: broadcast::Sender<WsEvent>,
    /// Channel of the "Play here" stream (PCM f32 to /ws/audio).
    pub browser_tx: broadcast::Sender<BrowserFrame>,
    pub(super) browser_spec: Arc<RwLock<Option<(u32, u16)>>>,
    exclusive: Arc<AtomicBool>,
    outputs_asked: Arc<AtomicU32>,
    /// Last probed CamillaDSP status (#82) — exposed to the web layer.
    pub(super) camilla_status: Arc<RwLock<CamillaStatus>>,
    /// true = DSP delegated to CamillaDSP (internal EQ/loudness short-circuited).
    dsp_external: Arc<AtomicBool>,
    dac_shared: Arc<AtomicBool>,
    pub(super) generation: Arc<AtomicU64>,
    /// Shuffle cycle order (#838), shared with the engine thread.
    /// Lock ordering: `state` first, `shuffle_order` inside its critical
    /// section (#838 iter 3) — see the `Engine` field doc.
    pub(super) shuffle_order: Arc<RwLock<Option<shuffle::ShuffleOrder>>>,
    pub(super) late: Arc<Mutex<Late>>,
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
        let outputs_asked = Arc::new(AtomicU32::new(0));
        let exclusive = Arc::new(AtomicBool::new(exclusive));
        let browser_spec = Arc::new(RwLock::new(None::<(u32, u16)>));
        let eq = Arc::new(RwLock::new(EqConfig::default()));
        let karaoke = Arc::new(RwLock::new(KaraokeCfg::default()));
        let crossfade_ms = Arc::new(AtomicU64::new(0));
        let gapless = Arc::new(AtomicBool::new(true));
        let loudness_lookup: Arc<RwLock<Option<LoudnessLookup>>> = Arc::new(RwLock::new(None));
        let resolved_lookup: Arc<RwLock<Option<ResolvedLookup>>> = Arc::new(RwLock::new(None));
        let bpm: Arc<Mutex<HashMap<String, f64>>> = Arc::new(Mutex::new(HashMap::new()));
        let camilla_status: Arc<RwLock<CamillaStatus>> =
            Arc::new(RwLock::new(CamillaStatus::default()));
        let dsp_external = Arc::new(AtomicBool::new(false));
        let dac_shared = Arc::new(AtomicBool::new(false));
        let shuffle_order = Arc::new(RwLock::new(None::<shuffle::ShuffleOrder>));
        let late = Arc::<Mutex<Late>>::default();

        // position clock: 2x / second
        {
            let state = state.clone();
            let frames_out = frames_out.clone();
            let cur_rate = cur_rate.clone();
            let events = events.clone();
            let resolved_lookup = resolved_lookup.clone();
            std::thread::spawn(move || {
                loop {
                    std::thread::sleep(Duration::from_millis(500));
                    let mut publish = false;
                    {
                        let mut st = lock::write(&state);
                        // read under the lock: never the position of one track
                        // on the title of another
                        let rate = cur_rate.load(Ordering::SeqCst);
                        let heard = frames_out.load(Ordering::SeqCst);
                        if st.status == PlayStatus::Playing {
                            st.position_secs = position_shown(heard, rate, st.duration_secs);
                            publish = true;
                        }
                    }
                    if publish {
                        let st = snapshot(&state, &resolved_lookup);
                        let _ = events.send(WsEvent::state(st));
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
            generation: generation.clone(),
            cur_rate,
            exclusive: exclusive.clone(),
            output: None,
            device_name: device.clone(),
            exclusive_recover_at: None,
            stall: crate::stall::StallWatchdog::new(std::time::Instant::now()),
            out_mode: out_mode.clone(),
            outputs_asked: outputs_asked.clone(),
            browser_tx: browser_tx.clone(),
            browser_spec: browser_spec.clone(),
            eq,
            karaoke,
            worker: None,
            mixer: None,
            pending_next: None,
            fading: None,
            tempo: 1.0,
            seeks_pending: 0,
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
            opened: false,
            pending_skip: None,
            prepare_next: None,
            prepare_opening: None,
            prepare_done_uri: None,
            gapless,
            loudness_lookup: loudness_lookup.clone(),
            resolved_lookup: resolved_lookup.clone(),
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
            late: late.clone(),
        };
        std::thread::spawn(move || engine.run());

        Arc::new(PlayerEngine {
            cmd_tx,
            state,
            events,
            browser_tx,
            browser_spec,
            exclusive,
            outputs_asked,
            loudness_lookup,
            resolved_lookup,
            bpm,
            camilla_status,
            dsp_external,
            dac_shared,
            generation,
            shuffle_order,
            late,
        })
    }

    /// Installs the loudness gain lookup (uri -> linear gain); called by
    /// the web layer which knows the library and the settings (#37).
    pub fn set_loudness_lookup(&self, f: Option<LoudnessLookup>) {
        *lock::write(&self.loudness_lookup) = f;
    }

    /// Installs the resolved-copy lookup (#833); called by the web layer
    /// which knows the sources and the match memory.
    pub fn set_resolved_lookup(&self, f: Option<ResolvedLookup>) {
        *lock::write(&self.resolved_lookup) = f;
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

    pub(super) fn send(&self, cmd: Command) {
        let _ = self.cmd_tx.send(cmd);
    }

    /// Changes a setting: the state is written here and only here, and the
    /// engine thread applies what it finds there. Written again when `cmd` is
    /// handled, an old value came back over a newer one (#1113).
    /// `cmd` leaves under the lock: the commands follow the order of the writes.
    fn change(&self, write: impl FnOnce(&mut PlayerState), cmd: Command) {
        let mut st = lock::write(&self.state);
        write(&mut st);
        self.send(cmd);
    }

    pub fn state(&self) -> PlayerState {
        snapshot(&self.state, &self.resolved_lookup)
    }
    pub fn play_uri(&self, uri: impl Into<String>) {
        self.send_replacing(Command::PlayUri(uri.into()));
    }
    pub fn play_queue(&self, tracks: Vec<Track>, index: usize) {
        self.send_replacing(Command::PlayQueue(tracks, index));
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
    /// Applies the playback settings (max volume, curve, bit-perfect mode) hot.
    pub fn apply_playback(&self, p: &PlaybackSettings) {
        self.change(
            |st| {
                st.max_volume = p.max_volume;
                st.volume_mode = match p.volume_mode {
                    VolumeMode::Disabled => "disabled".into(),
                    VolumeMode::Software => "software".into(),
                };
                // the current volume stays under the new maximum
                st.volume = st.volume.min(p.max_volume.max(1));
            },
            Command::ApplyPlayback(Box::new(p.clone())),
        );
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
        self.change(
            |st| st.volume = v.min(st.max_volume.clamp(1, 100)),
            Command::SettingChanged,
        );
    }
    pub fn set_muted(&self, m: bool) {
        self.change(|st| st.muted = m, Command::SettingChanged);
    }
    pub fn set_repeat(&self, r: RepeatMode) {
        self.set_repeat_and_stop(r, StopAfter::No);
    }
    /// Same as `set_repeat`, and whether playback stops after the track (#1096).
    pub fn set_repeat_and_stop(&self, repeat: RepeatMode, stop_after: StopAfter) {
        self.change(
            |st| {
                st.repeat = repeat;
                st.stop_after = stop_after;
            },
            Command::SettingChanged,
        );
    }
    pub fn set_shuffle(&self, s: bool) {
        self.change(|st| st.shuffle = s, Command::SetShuffle(s));
    }
    pub fn clear_queue(&self) {
        self.send_replacing(Command::ClearQueue);
    }
    /// Replaces the queue after the current track (Flow #120).
    pub fn replace_upcoming(&self, tracks: Vec<Track>) {
        self.send_replacing(Command::ReplaceUpcoming(tracks));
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
        self.change(
            |_| self.exclusive.store(on, Ordering::SeqCst),
            Command::SetExclusive(on),
        );
    }
    pub fn exclusive_enabled(&self) -> bool {
        self.exclusive.load(Ordering::SeqCst)
    }
    /// Switches the active output: local DAC or browser ("Play here").
    pub fn set_output_mode(&self, m: OutputMode) {
        self.change(
            |st| {
                st.output_mode = m;
                self.outputs_asked.fetch_add(1, Ordering::SeqCst);
            },
            Command::SetOutputMode(m),
        );
    }
    /// Switches the output to a Chromecast named `name` (#28); `None` keeps the
    /// persisted `cast:` device label.
    pub fn set_cast_output(&self, name: Option<String>) {
        let device = name.as_ref().map(|n| format!("cast:{n}"));
        self.change(
            |st| {
                if device.is_some() {
                    st.audio_device = device;
                }
                st.output_mode = OutputMode::Cast;
                self.outputs_asked.fetch_add(1, Ordering::SeqCst);
            },
            Command::SetCastOutput(name),
        );
    }
    /// Spec of the current browser stream (rate, channels), if a track is playing.
    pub fn browser_spec(&self) -> Option<(u32, u16)> {
        *lock::read(&self.browser_spec)
    }
}

/// Position in the track after `heard` frames. A decoder may give a little more
/// than the length announced, like the padding of an AAC file (#1078). A live
/// stream has no length (0).
fn position_shown(heard: u64, rate: u64, length: f64) -> f64 {
    let position = heard as f64 / rate.max(1) as f64;
    if length > 0.0 {
        position.min(length)
    } else {
        position
    }
}

#[cfg(test)]
#[path = "handle_tests.rs"]
mod tests;
