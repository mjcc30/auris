//! Shared web application state (`AppState`) and injected persistence hooks.

use std::collections::HashMap;
use std::net::SocketAddr;
use std::path::PathBuf;
use std::sync::{Arc, Mutex, RwLock};

use auris_core::{AlarmState, OutputMode, ReloadReport, RwLockExt, Settings, Source, StopReply};
use auris_library::Library;
use auris_player::{AudioOutput, PlayerEngine};
use auris_sources::SourcesManager;
use auris_updater::Updater;

use crate::{
    bluetooth, cast, downloads, extract, flow, lastfm, mpd, multiroom, oauth, recorder, ripcd,
    socketio, source_health, spotify,
};

/// Settings persistence sink (config.toml).
pub type SettingsSink = Arc<dyn Fn(&Settings) + Send + Sync>;

/// Audio output persistence sink (DAC + mode) in config.toml.
pub type PlayerSink = Arc<dyn Fn(Option<String>, OutputMode) + Send + Sync>;

/// Validated atomic config.toml restore sink (shared mutex with config sinks, #702).
/// `Ok(true)` when the restored file switches MPD off by its port (#1087).
pub type ConfigRestoreSink = Arc<dyn Fn(&[u8]) -> Result<bool, String> + Send + Sync>;

/// Asks for an orderly stop of the server and returns at once (#896).
pub type StopServer = Arc<dyn Fn() -> StopReply + Send + Sync>;

/// Re-reads config.toml into the running state, without persisting it (#896).
pub type ReloadConfig = Arc<dyn Fn(&AppState) -> Result<ReloadReport, String> + Send + Sync>;

/// Control of the server process by the `auris` command line (#896). The
/// binary owns the process and config.toml, so it provides both actions.
#[derive(Clone)]
pub struct ServerControl {
    pub stop: StopServer,
    pub reload: ReloadConfig,
}

/// Lists available audio devices (injectable for tests).
pub type DeviceLister = Arc<dyn Fn() -> Vec<auris_core::AudioDeviceInfo> + Send + Sync>;

/// External HTTP GET (lrclib.net, Wikipedia), injectable for tests.
/// Returns the body of a 2xx answer, else the status (`None`: no answer).
pub type ExtHttpGet = Arc<dyn Fn(&str) -> Result<String, Option<u16>> + Send + Sync>;

/// Shared web application state.
#[derive(Clone)]
pub struct AppState {
    pub engine: Arc<PlayerEngine>,
    pub library: Arc<Library>,
    pub sources: Arc<SourcesManager>,
    pub updater: Arc<Updater>,
    pub started_at: i64,
    /// Called after each source change (add/remove/toggle)
    /// to persist the config. `None` = no persistence (tests).
    pub sources_sink: Option<Arc<dyn Fn(Vec<Source>) + Send + Sync>>,
    /// Current settings (Settings menu, Volumio Nova style).
    pub settings: Arc<RwLock<Settings>>,
    /// Persists settings to config.toml. `None` = no persistence (tests).
    pub settings_sink: Option<SettingsSink>,
    /// Persists the chosen audio device + output mode (config.toml).
    /// `None` = no persistence (tests).
    pub player_sink: Option<PlayerSink>,
    /// Persists the WASAPI exclusive bit-perfect mode (config.toml `audio_exclusive`).
    /// `None` = no persistence (tests).
    pub exclusive_sink: Option<Arc<dyn Fn(bool) + Send + Sync>>,
    /// Persists the update channel (config.toml `update_channel`). `None` = no persistence (tests).
    pub channel_sink: Option<Arc<dyn Fn(String) + Send + Sync>>,
    /// Validates and atomically restores `config.toml` from a backup ZIP (#702).
    pub config_restore_sink: Option<ConfigRestoreSink>,
    /// Lists audio devices (default `AudioOutput::devices`).
    pub device_lister: Option<DeviceLister>,
    /// External HTTP GET (lrclib lyrics, Wikipedia bio, radio directory of the
    /// artist radio). `None` = real reqwest.
    pub ext_http: Option<ExtHttpGet>,
    /// Data directory (storage, logs, factory reset).
    pub data_dir: PathBuf,
    /// Allows restart/shutdown from the UI (config `power_control`).
    pub power_control: bool,
    /// Executes a power action. `None` = real system command.
    pub power_ops: Option<PowerOps>,
    /// Log file if file logging is active.
    pub log_path: Option<PathBuf>,
    /// Sleep timer / alarm state (tick 1x/s in `serve`).
    pub alarms: Arc<Mutex<AlarmState>>,
    /// MusicBrainz cache (recording entry per track) — #26, built on the fly.
    pub mb_cache: Arc<Mutex<Option<Arc<lastfm::MbCache>>>>,
    /// Address actually bound by `serve` (set at startup) —
    /// used as fallback for the base URL announced in SSDP/DLNA (#35).
    pub bound_addr: Arc<RwLock<Option<SocketAddr>>>,
    /// Multiroom: discovered peers (multicast beacon) + persisted groups (#23).
    pub multiroom: Arc<multiroom::MultiroomHub>,
    /// Community plugin host (#8 — docs/PLUGIN_SYSTEM.md).
    pub plugins: Arc<auris_plugins::PluginHost>,
    /// Injectable HTTP fetch for the plugin catalog (#154). `None` = real reqwest.
    pub plugin_fetch: Option<auris_plugins::catalog::HttpFetch>,
    /// Injectable HTTP fetch for the theme catalog (#155). `None` = real reqwest.
    pub theme_fetch: Option<auris_plugins::catalog::HttpFetch>,
    /// socket.io hub (Engine.IO v3) for Volumio mobile clients (#45).
    pub socketio: Arc<socketio::SocketIoHub>,
    /// Rip CD via whipper (#27).
    pub ripcd: Arc<ripcd::RipCdHub>,
    /// Recording of web radios "old-school style" (#101).
    pub recorder: Arc<recorder::RecorderHub>,
    pub downloads: Arc<downloads::DownloadsHub>,
    /// Latest source health probes (#117).
    pub health: Arc<source_health::HealthHub>,
    /// Active Flow state (#120): infinite queue + local taste profile.
    pub flow: Arc<flow::FlowHub>,
    /// MPD listener, switched live (#1087).
    pub mpd: Arc<mpd::MpdServer>,
    /// Spotify Connect via librespot (#24).
    pub spotify: Arc<spotify::SpotHub>,
    /// Bluetooth output (BlueZ bluetoothctl on Linux) — #34.
    pub bt: Arc<bluetooth::BluetoothHub>,
    /// Chromecast (CastV2) output: mDNS discovery + live PCM stream — #28.
    pub cast: Arc<cast::CastHub>,
    /// Pending OAuth redirect flows for account-based sources (#290/#289).
    pub oauth: Arc<oauth::OAuthHub>,
    /// ZIP archive extraction progress (#152).
    pub extract: Arc<extract::ExtractHub>,
    /// Login sessions (id -> expiration) for the optional access token (#97).
    pub sessions: Arc<RwLock<HashMap<String, i64>>>,
    /// Devices with an open UI and the "Play here" target (#668).
    pub live: Arc<crate::live::LiveClients>,
    /// Supervised rootless `tailscaled` (#886): started on demand before
    /// `up`/`serve` and at boot when its managed state exists, stopped with
    /// Auris. Tells every CLI invocation which socket to use.
    pub tailscale: Arc<auris_sources::tailscale::daemon::TailscaleDaemon>,
    /// Stop and reload from the command line (#896). `None` = not available (tests).
    pub control: Option<ServerControl>,
}

/// Power action (restart / shut down the host machine).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PowerAction {
    Reboot,
    Shutdown,
}

/// Hook executing a host power action (`None` in `AppState` = real OS command).
pub type PowerOps = Arc<dyn Fn(PowerAction) -> Result<(), String> + Send + Sync>;

impl AppState {
    /// Builds a state with default settings and no persistence.
    pub fn new(
        engine: Arc<PlayerEngine>,
        library: Arc<Library>,
        sources: Arc<SourcesManager>,
        updater: Arc<Updater>,
        data_dir: PathBuf,
    ) -> Self {
        let settings = Settings::default();
        sources.set_stream_cache_enabled(settings.playback.stream_cache_enabled);
        // Resolved copy of a playing Spotify track (#833): plain reads of
        // the match memory (chosen copy, then search cache), no network.
        // The production wiring lives in the binary (app.rs), next to the
        // loudness lookup; this covers AppState::new callers (tests).
        {
            let sources = sources.clone();
            engine.set_resolved_lookup(Some(Arc::new(move |uri: &str| sources.resolved_copy(uri))));
        }
        AppState {
            engine: engine.clone(),
            library,
            sources,
            updater,
            started_at: chrono::Utc::now().timestamp(),
            sources_sink: None,
            settings: Arc::new(RwLock::new(settings)),
            settings_sink: None,
            player_sink: None,
            exclusive_sink: None,
            channel_sink: None,
            config_restore_sink: None,
            device_lister: None,
            ext_http: None,
            multiroom: Arc::new(multiroom::MultiroomHub::new(
                data_dir.clone(),
                multiroom::peer_id(&data_dir),
            )),
            plugins: Arc::new(auris_plugins::PluginHost::new(&data_dir)),
            plugin_fetch: None,
            theme_fetch: None,
            socketio: socketio::SocketIoHub::new(),
            ripcd: ripcd::RipCdHub::new(),
            recorder: recorder::RecorderHub::new(),
            downloads: Arc::new(downloads::DownloadsHub::new(&data_dir)),
            health: Arc::new(source_health::HealthHub::new(&data_dir)),
            flow: Arc::new(Mutex::new(None)),
            mpd: Arc::default(),
            spotify: spotify::SpotHub::new(),
            bt: bluetooth::BluetoothHub::new(),
            cast: Arc::new(cast::CastHub::new(engine)),
            oauth: oauth::OAuthHub::new(),
            extract: Arc::new(extract::ExtractHub::default()),
            sessions: Arc::new(RwLock::new(HashMap::new())),
            live: Arc::default(),
            tailscale: Arc::new(auris_sources::tailscale::daemon::TailscaleDaemon::new(
                data_dir.clone(),
            )),
            data_dir,
            power_control: false,
            power_ops: None,
            log_path: None,
            alarms: Arc::new(Mutex::new(AlarmState::default())),
            mb_cache: Arc::new(Mutex::new(None)),
            bound_addr: Arc::new(RwLock::new(None)),
            control: None,
        }
    }

    /// Makes `new` the current settings and applies them live, without
    /// persisting them. The caller has validated them.
    pub fn apply_settings(&self, new: Settings) {
        // the CamillaDSP bridge (#82) only changes if the section changed (otherwise we would
        // re-probe the instance on every settings save)
        let camilla_changed = {
            let mut current = self.settings.write_or_recover();
            let changed = current.camilla != new.camilla;
            *current = new.clone();
            changed
        };
        self.sources
            .set_stream_cache_enabled(new.playback.stream_cache_enabled);
        self.sources
            .set_stream_order(new.sources.effective_stream_order());
        // applied live to the engine (max volume, curve, bit-perfect mode)
        self.engine.apply_playback(&new.playback);
        if camilla_changed {
            self.engine.apply_camilla(&new.camilla);
        }
        self.apply_mpd(new.network.mpd_server);
        // the MusicBrainz cache depends on settings (api_url): invalidate it (#26)
        lastfm::mb_cache_reset(self);
    }

    /// Replaces the source list without persisting it. Nothing changes when
    /// one of the sources is rejected.
    pub fn apply_sources(&self, new: Vec<Source>) -> auris_core::Result<()> {
        // a changed address makes the previous health probe stale (#314)
        for id in self.sources.replace_all(new)? {
            self.health.forget(&id);
        }
        Ok(())
    }

    pub(crate) fn persist_sources(&self) {
        if let Some(sink) = &self.sources_sink {
            sink(self.sources.list());
        }
    }

    pub(crate) fn persist_settings(&self) {
        if let Some(sink) = &self.settings_sink {
            sink(&self.settings.read_or_recover());
        }
    }

    pub(crate) fn list_devices(&self) -> Vec<auris_core::AudioDeviceInfo> {
        match &self.device_lister {
            Some(l) => l(),
            None => AudioOutput::devices(),
        }
    }

    pub(crate) fn persist_player(&self, device: Option<String>, mode: OutputMode) {
        if let Some(sink) = &self.player_sink {
            sink(device, mode);
        }
    }
}
