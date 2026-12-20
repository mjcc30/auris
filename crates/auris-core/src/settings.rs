//! Application settings (equivalent of Volumio Nova's "Settings" menu).
//!
//! Persisted in `<data-dir>/config.toml` (section `[settings]`), exposed via
//! `GET/PUT /api/settings`, applied to the playback engine on the fly.

use serde::{Deserialize, Serialize};

/// Built-in UI themes (reserved ids; any other id = a CSS theme pack
/// served by `/api/packs/theme/{id}.css`, embedded or dropped into
/// `<data-dir>/themes/`).
pub const BUILTIN_THEMES: &[&str] = &["dark", "light", "system"];

/// Text size levels (#178, Nova parity): applied by the UI as the CSS
/// variable `--text-scale` on `<html>`.
pub const TEXT_SCALE_LEVELS: &[&str] = &["small", "default", "large", "xlarge"];

/// Built-in languages (packs embedded in the UI); any other ISO
/// language (`xx` / `xx-YY`) can be provided by a community pack
/// `<data-dir>/locales/{lang}.json`.
pub const BUILTIN_LOCALES: &[&str] = &["fr", "en"];

/// Volume curve (like Volumio: "Natural (Logarithmic)" vs linear).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "lowercase")]
pub enum VolumeCurve {
    /// Logarithmic: gain = (v/100)^2 — natural perception.
    #[default]
    Logarithmic,
    /// Linear: gain = v/100.
    Linear,
}

/// Volume mode.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "lowercase")]
pub enum VolumeMode {
    /// Software volume (f32) applied in the callback — current default.
    #[default]
    Software,
    /// Bit-perfect: no processing, gain = 1.0, volume goes through the DAC/amp.
    Disabled,
}

/// Playback mode for DSD files (DSF/DFF).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "lowercase")]
pub enum DsdMode {
    /// DSD over PCM 24-bit to a DoP-compatible DAC.
    #[default]
    Dop,
    /// DSD converted to PCM (high frequency) — useful without a DoP DAC.
    Pcm,
    /// Raw DSD (`DSD_U32_BE`/`_LE`) on the ALSA `hw:` device, up to DSD512
    /// (Linux). Falls back to DoP (<= DSD256), then PCM, with a message.
    Native,
}

/// Frequencies of the parametric equalizer bands (ISO octaves, 10 bands).
pub const EQ_BAND_FREQS: [u32; 10] = [31, 62, 125, 250, 500, 1000, 2000, 4000, 8000, 16000];

/// Gain bound of an EQ band (±20 dB).
pub const EQ_MAX_GAIN_DB: f32 = 20.0;

/// One band of the parametric equalizer.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct EqBand {
    pub freq_hz: u32,
    /// Gain in dB, between -20 and +20.
    pub gain_db: f32,
}

/// Parametric equalizer settings (10 bands by default, gain 0 = flat).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct EqSettings {
    pub enabled: bool,
    pub bands: Vec<EqBand>,
}

impl Default for EqSettings {
    fn default() -> Self {
        EqSettings {
            enabled: false,
            bands: EQ_BAND_FREQS
                .iter()
                .map(|&freq_hz| EqBand {
                    freq_hz,
                    gain_db: 0.0,
                })
                .collect(),
        }
    }
}

/// Parses a "HH:MM" time (24 h). Returns (hour, minute) or None if invalid.
pub fn parse_hhmm(s: &str) -> Option<(u8, u8)> {
    let (hs, ms) = s.trim().split_once(':')?;
    if hs.is_empty() || hs.len() > 2 || ms.is_empty() || ms.len() > 2 {
        return None;
    }
    let h: u8 = hs.parse().ok()?;
    let m: u8 = ms.parse().ok()?;
    if h < 24 && m < 60 { Some((h, m)) } else { None }
}

/// Playback settings.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct PlaybackSettings {
    pub volume_curve: VolumeCurve,
    /// Maximum allowed volume (0-100). The current volume is capped by this value.
    pub max_volume: u8,
    pub volume_mode: VolumeMode,
    /// Gapless playback between tracks of the same format.
    pub gapless: bool,
    /// Cache Internet Archive tracks progressively on disk.
    pub stream_cache_enabled: bool,
    /// Crossfade between two tracks, in seconds (0 = direct,
    /// max 12). Only between tracks of the same format (sample rate/channels).
    pub crossfade_secs: f64,
    /// Resampling allowed (false = bit-perfect, no resampling).
    pub resampling: bool,
    pub dsd_mode: DsdMode,
    /// Sleep timer: after N minutes of playback, automatic pause.
    /// `None` = disabled (one-shot: must be set again each time).
    pub sleep_timer: Option<u32>,
    /// Wake-up time "HH:MM" (local time): resumes playback. `None` = disabled.
    pub wake_time: Option<String>,
    /// Parametric equalizer applied to the PCM stream (local DAC and "Play here").
    pub eq: EqSettings,
    /// Volume normalization via integrated R128 loudness (static gain per
    /// track, measured during library analysis). false = no gain (#37).
    pub loudness: bool,
    /// Loudness target in LUFS (streaming -14, EBU R128 broadcast -23).
    pub loudness_target_lufs: f64,
    /// Automatically skips AI-detected tracks (AI badge, #122).
    #[serde(default)]
    pub skip_ai: bool,
    /// "Sing" karaoke mode (#119): attenuates the center channel (lead vocals)
    /// via local mid/side DSP. false = bit-exact bypass, no processing.
    #[serde(default)]
    pub karaoke: bool,
    /// Vocal reduction intensity, 0–100 % (default 70).
    #[serde(default = "default_karaoke_intensity")]
    pub karaoke_intensity: u8,
    /// Beat-matched automix (#121): crossfade aligned on the beat (BPM
    /// of both tracks) + slight tempo stretch (< 5 %) of the next track.
    /// false = no processing, bit-perfect.
    #[serde(default)]
    pub automix: bool,
    /// Maximum Automix fade duration in seconds (0–12, default 8).
    #[serde(default = "default_automix_max_secs")]
    pub automix_max_secs: u8,
}

fn default_karaoke_intensity() -> u8 {
    70
}

fn default_automix_max_secs() -> u8 {
    8
}

impl Default for PlaybackSettings {
    fn default() -> Self {
        PlaybackSettings {
            volume_curve: VolumeCurve::Logarithmic,
            max_volume: 100,
            volume_mode: VolumeMode::Software,
            gapless: true,
            stream_cache_enabled: true,
            crossfade_secs: 0.0,
            resampling: false,
            dsd_mode: DsdMode::Dop,
            sleep_timer: None,
            wake_time: None,
            eq: EqSettings::default(),
            loudness: false,
            loudness_target_lufs: -14.0,
            skip_ai: false,
            karaoke: false,
            karaoke_intensity: default_karaoke_intensity(),
            automix: false,
            automix_max_secs: default_automix_max_secs(),
        }
    }
}

/// UI appearance settings.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct AppearanceSettings {
    /// Theme id: `dark` / `light` / `system` (built-in) or id of a community
    /// CSS theme pack (e.g. `aurora`).
    pub theme: String,
    /// UI language (ISO code `xx` or `xx-YY`, e.g. `fr`, `en`).
    pub language: String,
    /// Accent color in `#RRGGBB` format (default `#D4AF37`, charter gold).
    pub accent: String,
    /// Optional background image (URL or path served by the UI).
    pub background: Option<String>,
    /// Per-theme settings values (#155): key -> value, the keys are
    /// declared by the active theme pack schema (`<data-dir>/themes/{id}.json`).
    #[serde(default)]
    pub theme_settings: std::collections::BTreeMap<String, String>,
    /// Text size level (#178): one of [`TEXT_SCALE_LEVELS`].
    pub text_scale: String,
}

impl Default for AppearanceSettings {
    fn default() -> Self {
        AppearanceSettings {
            theme: "dark".into(),
            language: "fr".into(),
            accent: "#D4AF37".into(),
            background: None,
            theme_settings: std::collections::BTreeMap::new(),
            text_scale: "default".into(),
        }
    }
}

/// System settings.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct SystemSettings {
    /// Displayed device name (LAN discovery, UI).
    pub device_name: String,
    /// IANA timezone (e.g. `Europe/Paris`) — cosmetic for the UI.
    pub timezone: Option<String>,
    /// Optional access token (#97): when set, the API/UI require
    /// authentication (session cookie or `Bearer <token>`).
    pub access_token: Option<String>,
    /// Auris is served behind a TLS reverse proxy (#850): the `auris_session`
    /// cookie then carries `Secure`, even when the proxy sends no
    /// `X-Forwarded-Proto` header.
    pub behind_tls_proxy: bool,
}

impl Default for SystemSettings {
    fn default() -> Self {
        SystemSettings {
            device_name: "auris".into(),
            timezone: None,
            access_token: None,
            behind_tls_proxy: false,
        }
    }
}

/// Network settings (info + hostname + DLNA speaker).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct NetworkSettings {
    /// Desired hostname (applied on a best-effort basis per OS, Linux only).
    pub hostname: Option<String>,
    /// DLNA speaker (UPnP MediaRenderer): Auris advertises an AVTransport +
    /// RenderingControl over SSDP to receive pushed content (#35).
    pub dlna_renderer: bool,
}

impl Default for NetworkSettings {
    fn default() -> Self {
        NetworkSettings {
            hostname: None,
            dlna_renderer: true,
        }
    }
}

/// Source settings (toggles of Nova's Sources page).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct SourcesSettings {
    /// Metadata scan at indexing time (tags + covers).
    pub metadata_discovery: bool,
    /// Periodic health probe of active sources (#117), every 30 min.
    pub health_check: bool,
}

impl Default for SourcesSettings {
    fn default() -> Self {
        SourcesSettings {
            metadata_discovery: true,
            health_check: false,
        }
    }
}

/// Last.fm settings (scrobble + "now playing") — #26.
/// The API key + shared secret come from `https://www.last.fm/api/account/create` ;
/// the session (`sk`) is obtained via the auth.getToken flow → web authorization → auth.getSession.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(default)]
pub struct LastfmSettings {
    pub enabled: bool,
    /// API key (32 hex characters) of the Last.fm account.
    pub api_key: String,
    /// Shared secret of the API account (shown on the account page).
    pub shared_secret: String,
    /// Session key (`sk`) obtained after authorization — required to scrobble.
    pub session_key: String,
    /// API endpoint (default `https://ws.audioscrobbler.com/2.0/`) — overridable
    /// for tests.
    pub api_url: Option<String>,
}

/// ListenBrainz settings (scrobble to a public or self-hosted server) — #108.
/// The user token is found on the ListenBrainz account page
/// (`https://listenbrainz.org/settings/` or the self-hosted instance).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(default)]
pub struct ListenBrainzSettings {
    pub enabled: bool,
    /// ListenBrainz user token (authentication `Authorization: Token …`).
    pub user_token: String,
    /// API base URL — default `https://api.listenbrainz.org`, overridable
    /// for a self-hosted server (e.g. `https://lb.mondomaine.tld`).
    pub base_url: Option<String>,
}

/// Discord Rich Presence settings — #115.
/// Shows the current playback in the Discord profile via local IPC
/// (no Discord account required server-side; the app is registered on
/// <https://discord.com/developers/applications> to get the client_id).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(default)]
pub struct DiscordSettings {
    pub enabled: bool,
    /// Discord application client ID (18-20 digits).
    pub client_id: String,
}

/// Spotify Connect settings (librespot as a child process) — #24.
/// Auris appears as a speaker in the Spotify app; the stream is provided
/// by Spotify to the authenticated client (no DRM circumvented).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct SpotifySettings {
    pub enabled: bool,
    /// Speaker name shown in the Spotify app (empty = device name).
    pub device_name: String,
    /// Spotify username (legacy auth, with `password`).
    pub username: String,
    /// Spotify password — leave empty if `credentials_path` is set.
    pub password: String,
    /// Path to a librespot `credentials.json` (recommended auth, OAuth).
    pub credentials_path: String,
    /// Stream bitrate: 96, 160 or 320 kbps.
    pub bitrate: u16,
    /// Librespot backend (empty = auto: `rodio` on Windows, `alsa` otherwise).
    pub backend: String,
    /// ALSA device (backend `alsa`; "default" = system output).
    pub alsa_device: String,
    /// Librespot cache directory (empty = `<data-dir>/spotify-cache`).
    pub cache_dir: String,
}

impl Default for SpotifySettings {
    fn default() -> Self {
        SpotifySettings {
            enabled: false,
            device_name: String::new(),
            username: String::new(),
            password: String::new(),
            credentials_path: String::new(),
            bitrate: 320,
            backend: String::new(),
            alsa_device: "default".to_string(),
            cache_dir: String::new(),
        }
    }
}

impl SpotifySettings {
    /// Librespot field constraints (#24): allowed bitrate and bounded speaker
    /// name. Shared with the Spotify source validation (#737) so a source
    /// created in Sources cannot pass values librespot would reject.
    pub fn validate_librespot(&self) -> Result<(), String> {
        if ![96, 160, 320].contains(&self.bitrate) {
            return Err(format!(
                "spotify.bitrate doit être 96, 160 ou 320 (reçu: {})",
                self.bitrate
            ));
        }
        if self.device_name.trim().len() > 64 {
            return Err("spotify.device_name doit faire au plus 64 caractères".into());
        }
        Ok(())
    }
}

/// Bluetooth audio output ("Wireless Output Manager" equivalent) — #34.
/// Device management (scan / pair / connect) goes through BlueZ `bluetoothctl`
/// on Linux; on Windows, pairing is done in the OS settings and connected
/// Bluetooth devices appear as regular WASAPI outputs (`is_bluetooth`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct BluetoothSettings {
    /// Expose the Bluetooth section and allow auto-connect of trusted devices.
    pub enabled: bool,
    /// Reconnect trusted devices automatically at startup (Linux/BlueZ).
    pub auto_connect: bool,
    /// Preferred Bluetooth output: MAC `AA:BB:CC:DD:EE:FF` (Linux/BlueZ) or a
    /// device-name fragment (Windows). Empty = none.
    pub preferred: String,
}

impl Default for BluetoothSettings {
    fn default() -> Self {
        BluetoothSettings {
            enabled: false,
            auto_connect: true,
            preferred: String::new(),
        }
    }
}

/// Chromecast (CastV2) remote output — #28: mDNS discovery of
/// `_googlecast._tcp.local.` + CastV2 channel to serve the live PCM stream.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct CastSettings {
    /// Run mDNS discovery and expose /api/cast/* (disable on locked-down LANs).
    pub enabled: bool,
}

impl Default for CastSettings {
    fn default() -> Self {
        CastSettings { enabled: true }
    }
}

/// MusicBrainz settings (recording page: release, label, tags, ISRC, rating) — #26.
/// The WS2 API is public, no key needed; max 1 request/s (client-side rate limit).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct MusicBrainzSettings {
    pub enabled: bool,
    /// WS2 base (default `https://musicbrainz.org/ws/2`) — overridable for tests.
    pub api_url: Option<String>,
}

impl Default for MusicBrainzSettings {
    fn default() -> Self {
        MusicBrainzSettings {
            enabled: true,
            api_url: None,
        }
    }
}

/// Bridge mode to CamillaDSP (convolution / room correction) — #82.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "lowercase")]
pub enum CamillaMode {
    /// Loopback (ALSA loopback or equivalent): the PCM stream is routed to the
    /// CamillaDSP capture device (`capture_device`, e.g.
    /// `camilladsp`), which processes it (FIR, convolution) then plays it on the DAC.
    #[default]
    Loopback,
    /// Named pipe (FIFO): the raw f32le PCM stream is written to the FIFO
    /// `capture_device` (`File`/`RawFile` capture on the CamillaDSP side).
    Pipe,
    /// Websocket only: no audio rerouting, we drive a
    /// CamillaDSP instance (profile selection) that handles the output otherwise.
    Websocket,
}

/// CamillaDSP bridge settings — #82. When `enabled`, Auris delegates the
/// processing (EQ/convolution) to a reachable CamillaDSP instance, with
/// fallback to the internal DSP if it is unavailable (`fallback_internal`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct CamillaSettings {
    /// Delegate processing to CamillaDSP (false = internal DSP #37).
    pub enabled: bool,
    pub mode: CamillaMode,
    /// CamillaDSP websocket URL (default `ws://127.0.0.1:1234`).
    pub ws_url: String,
    /// Loopback mode: capture device name (e.g. `camilladsp`);
    /// pipe mode: path of the FIFO. Ignored in websocket mode.
    pub capture_device: String,
    /// Profile (config file) to activate on connect via
    /// `SetConfigName`. `None` = leave CamillaDSP's current profile.
    pub profile: Option<String>,
    /// If CamillaDSP is unreachable or the capture device is unavailable:
    /// fall back to the internal DSP + normal output (true, default) rather than
    /// staying silent.
    pub fallback_internal: bool,
}

impl Default for CamillaSettings {
    fn default() -> Self {
        CamillaSettings {
            enabled: false,
            mode: CamillaMode::Loopback,
            ws_url: "ws://127.0.0.1:1234".into(),
            capture_device: "camilladsp".into(),
            profile: None,
            fallback_internal: true,
        }
    }
}

/// Status of a probed CamillaDSP instance (GET /api/camilla/status) — #82.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Default)]
pub struct CamillaStatus {
    pub reachable: bool,
    /// CamillaDSP version (`GetVersion` response).
    pub version: Option<String>,
    /// Internal state ("Running", "Paused", … — `GetStatus` response).
    pub state: Option<String>,
    /// Active profile on the CamillaDSP side (`GetConfigName`).
    pub active_profile: Option<String>,
    /// Available profiles (configs) (`GetConfigNames`).
    pub profiles: Vec<String>,
    /// Probe error message, if unreachable.
    pub error: Option<String>,
}

/// Default community plugin registry index.json (#154).
pub const DEFAULT_PLUGIN_REGISTRY_URL: &str =
    "https://raw.githubusercontent.com/mjcc30/auris-plugins/main/index.json";

/// Plugin-catalog settings (#154): community registry URL.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct PluginsSettings {
    /// URL of the community registry `index.json` (catalog tab, Settings -> Plugins).
    pub registry_url: String,
}

impl Default for PluginsSettings {
    fn default() -> Self {
        PluginsSettings {
            registry_url: DEFAULT_PLUGIN_REGISTRY_URL.to_string(),
        }
    }
}

/// Core feature modules that can be toggled (#155): ids used by
/// `ModulesSettings` and the Settings -> Modules page.
pub const CORE_MODULES: &[&str] = &[
    "flow",
    "automix",
    "sing",
    "cover_flow",
    "ai_badge",
    "rich_presence",
    "offline",
];

/// Core modules (#155): integrated features with an on/off switch,
/// persisted in config.toml and applied live (Settings -> Modules).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct ModulesSettings {
    /// Flow (continuous queue mode).
    pub flow: bool,
    /// Beat-matched automix.
    pub automix: bool,
    /// Sing (karaoke mode).
    pub sing: bool,
    /// Cover Flow / Classipod.
    pub cover_flow: bool,
    /// AI badge on covers.
    pub ai_badge: bool,
    /// Rich Presence (Discord RPC).
    pub rich_presence: bool,
    /// Offline downloads.
    pub offline: bool,
}

impl Default for ModulesSettings {
    fn default() -> Self {
        ModulesSettings {
            flow: true,
            automix: true,
            sing: true,
            cover_flow: true,
            ai_badge: true,
            rich_presence: true,
            offline: true,
        }
    }
}

pub const DEFAULT_THEME_REGISTRY_URL: &str =
    "https://raw.githubusercontent.com/mjcc30/auris-themes/main/index.json";

/// Theme catalog settings (#155): community theme registry URL.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct ThemesSettings {
    /// URL of the community theme registry `index.json`.
    pub registry_url: String,
}

impl Default for ThemesSettings {
    fn default() -> Self {
        ThemesSettings {
            registry_url: DEFAULT_THEME_REGISTRY_URL.to_string(),
        }
    }
}

/// All settings, root of the `[settings]` section of config.toml.
/// Home screen settings (#439: pinnable quick actions, Nova-style).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Default)]
pub struct HomeSettings {
    /// Pinned quick actions shown on the home screen, insertion order, max 3.
    /// Encoded as `source:<id>` | `radio:<id>` | `folder:<src-uri>`.
    #[serde(default)]
    pub quick_actions: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Default)]
#[serde(default)]
pub struct Settings {
    pub playback: PlaybackSettings,
    pub appearance: AppearanceSettings,
    pub system: SystemSettings,
    pub network: NetworkSettings,
    pub sources: SourcesSettings,
    pub lastfm: LastfmSettings,
    pub listenbrainz: ListenBrainzSettings,
    pub discord: DiscordSettings,
    pub musicbrainz: MusicBrainzSettings,
    pub spotify: SpotifySettings,
    pub bluetooth: BluetoothSettings,
    pub cast: CastSettings,
    pub camilla: CamillaSettings,
    pub hardware: HardwareSettings,
    pub plugins: PluginsSettings,
    pub themes: ThemesSettings,
    pub modules: ModulesSettings,
    /// Home screen (#439): pinned quick actions.
    pub home: HomeSettings,
}

impl Settings {
    /// Reads a core module toggle by id (#155). Unknown id = false.
    pub fn modules_field(&self, id: &str) -> bool {
        match id {
            "flow" => self.modules.flow,
            "automix" => self.modules.automix,
            "sing" => self.modules.sing,
            "cover_flow" => self.modules.cover_flow,
            "ai_badge" => self.modules.ai_badge,
            "rich_presence" => self.modules.rich_presence,
            "offline" => self.modules.offline,
            _ => false,
        }
    }

    /// Sets a core module toggle by id (#155). Unknown id = error.
    pub fn set_module(&mut self, id: &str, on: bool) -> Result<(), String> {
        match id {
            "flow" => self.modules.flow = on,
            "automix" => self.modules.automix = on,
            "sing" => self.modules.sing = on,
            "cover_flow" => self.modules.cover_flow = on,
            "ai_badge" => self.modules.ai_badge = on,
            "rich_presence" => self.modules.rich_presence = on,
            "offline" => self.modules.offline = on,
            other => return Err(format!("module inconnu: {other}")),
        }
        Ok(())
    }

    /// Validation before persisting. Returns a clear error message (HTTP 400).
    pub fn validate(&self) -> Result<(), String> {
        // Bluetooth preferred output (#34): empty, a MAC, or a name fragment.
        let pref = self.bluetooth.preferred.trim();
        if !pref.is_empty() {
            if pref.contains(':') {
                let mac_ok = pref.len() == 17
                    && pref
                        .split(':')
                        .all(|g| g.len() == 2 && g.chars().all(|c| c.is_ascii_hexdigit()));
                if !mac_ok {
                    return Err(format!(
                        "bluetooth.preferred doit être une MAC `AA:BB:CC:DD:EE:FF` ou un nom (reçu: `{pref}`)"
                    ));
                }
            } else if pref.len() > 64 {
                return Err("bluetooth.preferred: nom trop long (64 max)".into());
            }
        }
        if self.playback.max_volume == 0 || self.playback.max_volume > 100 {
            return Err("max_volume doit être entre 1 et 100".into());
        }
        let xf = self.playback.crossfade_secs;
        if !xf.is_finite() || xf < 0.0 || xf > 12.0 {
            return Err("crossfade_secs doit être entre 0 et 12".into());
        }
        if self.playback.automix_max_secs > 12 {
            return Err("automix_max_secs doit être entre 0 et 12".into());
        }
        let a = self.appearance.accent.trim();
        let hex_ok =
            a.len() == 7 && a.starts_with('#') && a[1..].chars().all(|c| c.is_ascii_hexdigit());
        if !hex_ok {
            return Err(format!(
                "accent doit être une couleur hex `#RRGGBB` (reçu: `{a}`)"
            ));
        }
        // theme: built-in id or pack id (alphanumeric + dash, e.g. `aurora`)
        let th = self.appearance.theme.trim();
        let theme_ok = BUILTIN_THEMES.contains(&th)
            || (!th.is_empty()
                && th.len() <= 64
                && th
                    .chars()
                    .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '-'));
        if !theme_ok {
            return Err(format!(
                "theme doit être dark/light/system ou un id de pack [a-z0-9-] (reçu: `{th}`)"
            ));
        }
        // language: simplified ISO code `xx` or `xx-YY` (built-in or community language pack)
        let lang = self.appearance.language.trim();
        let lang_ok = (lang.len() == 2 && lang.chars().all(|c| c.is_ascii_lowercase()))
            || (lang.len() == 5
                && lang.chars().enumerate().all(|(i, c)| {
                    if i == 2 {
                        c == '-'
                    } else if i < 2 {
                        c.is_ascii_lowercase()
                    } else {
                        c.is_ascii_uppercase()
                    }
                }));
        if !lang_ok {
            return Err(format!(
                "language doit être un code ISO `xx` ou `xx-YY` (reçu: `{lang}`)"
            ));
        }
        // text_scale (#178): one of TEXT_SCALE_LEVELS
        let ts = self.appearance.text_scale.trim();
        if !TEXT_SCALE_LEVELS.contains(&ts) {
            return Err(format!(
                "text_scale doit être l'un de {} (reçu: `{ts}`)",
                TEXT_SCALE_LEVELS.join(" / ")
            ));
        }
        // per-theme settings (#155): bounded keys/values
        for (k, v) in &self.appearance.theme_settings {
            if k.is_empty() || k.len() > 64 || v.len() > 512 {
                return Err(format!(
                    "theme_settings: clé (1-64 car.) et valeur (<= 512 car.) bornées (reçu: `{k}`)"
                ));
            }
        }
        let name = self.system.device_name.trim();
        if name.is_empty() || name.len() > 64 {
            return Err("device_name doit faire entre 1 et 64 caractères".into());
        }
        if let Some(tok) = &self.system.access_token {
            let t = tok.trim();
            if !t.is_empty() && !(6..=128).contains(&t.len()) {
                return Err("access_token doit faire entre 6 et 128 caractères".into());
            }
        }
        if let Some(m) = self.playback.sleep_timer
            && (m == 0 || m > 480)
        {
            return Err("sleep_timer doit être entre 1 et 480 minutes".into());
        }
        if let Some(w) = &self.playback.wake_time
            && parse_hhmm(w).is_none()
        {
            return Err(format!(
                "wake_time doit être au format HH:MM 24 h (reçu: `{w}`)"
            ));
        }
        // home.quick_actions (#439): max 3, bounded `kind:id` encoding
        if self.home.quick_actions.len() > 3 {
            return Err("home.quick_actions: 3 actions rapides maximum".into());
        }
        for qa in &self.home.quick_actions {
            let valid = ["source:", "radio:", "folder:"]
                .iter()
                .any(|p| qa.starts_with(p) && qa.len() > p.len() && qa.len() <= 512);
            if !valid {
                return Err(format!(
                    "home.quick_actions: entrée invalide `{qa}` (attendu `source:<id>`, `radio:<id>` ou `folder:<uri>`)"
                ));
            }
        }
        let eq = &self.playback.eq;
        if eq.bands.len() > 32 {
            return Err("l'égaliseur accepte au plus 32 bandes".into());
        }
        for b in &eq.bands {
            if b.freq_hz < 20 || b.freq_hz > 20000 {
                return Err(format!(
                    "fréquence de bande EQ hors plage 20-20000 Hz: {}",
                    b.freq_hz
                ));
            }
            if !b.gain_db.is_finite() || b.gain_db.abs() > EQ_MAX_GAIN_DB {
                return Err(format!(
                    "gain de bande EQ hors plage ±{EQ_MAX_GAIN_DB} dB: {}",
                    b.gain_db
                ));
            }
        }
        // Last.fm (#26): if enabled, all 3 credentials are required and the
        // API key must be hexadecimal (32 characters on the Last.fm side).
        let lf = &self.lastfm;
        if lf.enabled {
            if lf.api_key.trim().is_empty()
                || lf.shared_secret.trim().is_empty()
                || lf.session_key.trim().is_empty()
            {
                return Err(
                    "Last.fm activé : api_key, shared_secret et session_key sont requis".into(),
                );
            }
            let k = lf.api_key.trim();
            if !k.chars().all(|c| c.is_ascii_hexdigit()) || k.len() != 32 {
                return Err(format!(
                    "lastfm.api_key doit être une clé API hex de 32 caractères (reçu: `{k}`)"
                ));
            }
        }
        // Spotify Connect (#24): allowed bitrate, bounded speaker name, and
        // if enabled an account is required (credentials or credentials.json).
        let sp = &self.spotify;
        sp.validate_librespot()?;
        if sp.enabled && sp.username.trim().is_empty() && sp.credentials_path.trim().is_empty() {
            return Err(
                "Spotify Connect activé : renseignez username+password ou credentials_path".into(),
            );
        }
        // CamillaDSP (#82): ws:// or wss:// websocket URL with a host, and
        // capture device set except in "websocket" mode.
        let ca = &self.camilla;
        let url = ca.ws_url.trim();
        let scheme_ok = url.starts_with("ws://") || url.starts_with("wss://");
        let authority = url
            .strip_prefix("wss://")
            .or_else(|| url.strip_prefix("ws://"))
            .unwrap_or("");
        let url_ok = scheme_ok
            && url.len() <= 256
            && !authority.is_empty()
            && !authority.chars().any(char::is_whitespace);
        if !url_ok {
            return Err(format!(
                "camilla.ws_url doit être une URL ws:// ou wss:// avec hôte (reçu: `{url}`)"
            ));
        }
        if ca.mode != CamillaMode::Websocket {
            let cd = ca.capture_device.trim();
            if cd.is_empty() || cd.len() > 256 {
                return Err(
                    "camilla.capture_device est requis (hors mode websocket), 1-256 caractères"
                        .into(),
                );
            }
        }
        if let Some(p) = &ca.profile {
            let p = p.trim();
            if p.is_empty() || p.len() > 128 {
                return Err("camilla.profile doit faire entre 1 et 128 caractères".into());
            }
        }
        Ok(())
    }
}

/// Action triggered by a GPIO button or an IR remote key (#43).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum RemoteAction {
    PlayPause,
    Play,
    Pause,
    Stop,
    Next,
    Prev,
    VolumeUp,
    VolumeDown,
    Mute,
}

impl RemoteAction {
    pub fn as_str(&self) -> &'static str {
        match self {
            RemoteAction::PlayPause => "play_pause",
            RemoteAction::Play => "play",
            RemoteAction::Pause => "pause",
            RemoteAction::Stop => "stop",
            RemoteAction::Next => "next",
            RemoteAction::Prev => "prev",
            RemoteAction::VolumeUp => "volume_up",
            RemoteAction::VolumeDown => "volume_down",
            RemoteAction::Mute => "mute",
        }
    }
}

/// Pull resistance of a GPIO input (#43): button between the pin and GND
/// (`up`, default), between the pin and 3.3V (`down`), or floating (`none`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "snake_case")]
pub enum GpioPull {
    #[default]
    Up,
    Down,
    None,
}

/// Physical GPIO button (Raspberry Pi, #43): BCM pin -> playback action.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct GpioButton {
    pub pin: u32,
    pub action: RemoteAction,
    pub pull: GpioPull,
}

impl Default for GpioButton {
    fn default() -> Self {
        GpioButton {
            pin: 0,
            action: RemoteAction::PlayPause,
            pull: GpioPull::Up,
        }
    }
}

/// IR remote key (lircd) -> playback action (#43).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct IrKey {
    pub key: String,
    pub action: RemoteAction,
}

impl Default for IrKey {
    fn default() -> Self {
        IrKey {
            key: String::new(),
            action: RemoteAction::PlayPause,
        }
    }
}

/// Hardware section: GPIO buttons (Linux gpiochip) + IR receiver (lirc) — #43.
/// Empty by default: no hardware remote active.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct HardwareSettings {
    /// GPIO chip (Linux chardev): "gpiochip0" by default.
    pub gpio_chip: String,
    /// Configured BCM pins (empty = GPIO inactive).
    pub gpio_buttons: Vec<GpioButton>,
    /// lircd socket: "/run/lirc/lircd" by default.
    pub lirc_socket: String,
    /// Mapped IR keys (empty = IR inactive).
    pub ir_keys: Vec<IrKey>,
}

impl Default for HardwareSettings {
    fn default() -> Self {
        HardwareSettings {
            gpio_chip: "gpiochip0".into(),
            gpio_buttons: Vec::new(),
            lirc_socket: "/run/lirc/lircd".into(),
            ir_keys: Vec::new(),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn behind_tls_proxy_defaults_to_false_850() {
        assert!(!Settings::default().system.behind_tls_proxy);
        // Legacy config without the key -> false, other fields kept.
        let old: Settings = serde_json::from_str(r#"{"system":{"device_name":"x"}}"#).unwrap();
        assert!(!old.system.behind_tls_proxy);
        let on: Settings = serde_json::from_str(r#"{"system":{"behind_tls_proxy":true}}"#).unwrap();
        assert!(on.system.behind_tls_proxy);
    }

    #[test]
    fn bluetooth_defaults_34() {
        let b = BluetoothSettings::default();
        assert!(!b.enabled);
        assert!(b.auto_connect);
        assert_eq!(b.preferred, "");
        // Fresh settings: field present with defaults
        let s = Settings::default();
        assert!(!s.bluetooth.enabled);
        assert!(s.bluetooth.auto_connect);
        // Legacy JSON without the `bluetooth` key -> defaults, no error
        let old = r#"{"playback":{"max_volume":80}}"#;
        let s2: Settings = serde_json::from_str(old).unwrap();
        assert!(!s2.bluetooth.enabled);
        assert!(s2.bluetooth.auto_connect);
        assert_eq!(s2.playback.max_volume, 80);
        // BluetoothSettings partiel -> serde(default) au niveau champ
        let b2: BluetoothSettings = serde_json::from_str(r#"{"enabled":true}"#).unwrap();
        assert!(b2.enabled);
        assert!(b2.auto_connect);
    }

    #[test]
    fn cast_defaults_28() {
        let s = Settings::default();
        assert!(s.cast.enabled);
        // Legacy JSON without the `cast` key -> default (enabled), no error
        let s2: Settings = serde_json::from_str("{}").unwrap();
        assert!(s2.cast.enabled);
    }

    #[test]
    fn bluetooth_validate_preferred_34() {
        let mut s = Settings::default();
        s.bluetooth.preferred = "AA:BB:CC:DD:EE:FF".into();
        assert!(s.validate().is_ok());
        s.bluetooth.preferred = "Eris Sub".into();
        assert!(s.validate().is_ok());
        s.bluetooth.preferred = "not:a:mac".into();
        assert!(s.validate().is_err());
        s.bluetooth.preferred = "AA:BB:CC".into();
        assert!(s.validate().is_err());
    }

    #[test]
    fn defauts_sains() {
        let s = Settings::default();
        assert_eq!(s.playback.volume_curve, VolumeCurve::Logarithmic);
        assert_eq!(s.playback.max_volume, 100);
        assert_eq!(s.playback.volume_mode, VolumeMode::Software);
        assert!(s.playback.gapless);
        assert!(!s.playback.resampling);
        assert_eq!(s.playback.dsd_mode, DsdMode::Dop);
        let native: Settings = toml::from_str("[playback]\ndsd_mode = \"native\"\n").unwrap();
        assert_eq!(native.playback.dsd_mode, DsdMode::Native);
        assert_eq!(s.playback.sleep_timer, None);
        assert_eq!(s.playback.wake_time, None);
        assert!(!s.playback.eq.enabled);
        assert_eq!(s.playback.eq.bands.len(), EQ_BAND_FREQS.len());
        assert!(s.playback.eq.bands.iter().all(|b| b.gain_db == 0.0));
        assert!(!s.playback.karaoke);
        assert_eq!(s.playback.karaoke_intensity, 70);
        assert!(!s.playback.automix);
        assert_eq!(s.playback.automix_max_secs, 8);
        assert_eq!(s.appearance.theme, "dark");
        assert_eq!(s.appearance.accent, "#D4AF37");
        assert_eq!(s.system.device_name, "auris");
        assert!(s.sources.metadata_discovery);
        assert!(!s.sources.health_check);
        assert!(!s.spotify.enabled);
        assert_eq!(s.spotify.bitrate, 320);
        assert!(!s.camilla.enabled);
        assert_eq!(s.camilla.mode, CamillaMode::Loopback);
        assert_eq!(s.camilla.ws_url, "ws://127.0.0.1:1234");
        assert!(s.camilla.fallback_internal);
        assert_eq!(s.themes.registry_url, DEFAULT_THEME_REGISTRY_URL);
        assert!(CORE_MODULES.iter().all(|m| s.modules_field(m)));
        assert!(s.appearance.theme_settings.is_empty());
        s.validate().unwrap();
    }

    #[test]
    fn modules_et_theme_settings() {
        let mut s = Settings::default();
        // every module is on by default and toggleable
        for m in CORE_MODULES {
            assert!(s.modules_field(m));
            s.set_module(m, false).unwrap();
            assert!(!s.modules_field(m));
            s.validate().unwrap();
        }
        // unknown module id rejected
        assert!(s.set_module("nope", true).is_err());
        // theme_settings: bounded, persisted, validated
        s.appearance
            .theme_settings
            .insert("accent".into(), "#FF4081".into());
        s.validate().unwrap();
        s.appearance
            .theme_settings
            .insert("k".repeat(65), "x".into());
        assert!(s.validate().is_err());
        s.appearance.theme_settings.clear();
        s.appearance
            .theme_settings
            .insert("k".into(), "v".repeat(513));
        assert!(s.validate().is_err());
        s.appearance.theme_settings.clear();
        // registry URL is a plain string, default provided
        assert_eq!(s.themes.registry_url, DEFAULT_THEME_REGISTRY_URL);
        s.themes.registry_url = "https://example.com/themes.json".into();
        s.validate().unwrap();
    }

    #[test]
    fn home_quick_actions() {
        // #439: home quick actions are empty by default, max 3, encoded as
        // `source:<id>` / `radio:<id>` / `folder:<uri>`, persisted in JSON.
        let mut s = Settings::default();
        assert!(s.home.quick_actions.is_empty());
        s.validate().unwrap();
        s.home.quick_actions = vec![
            "source:nas1".into(),
            "radio:radio-live".into(),
            "folder:src://nas1/Music".into(),
        ];
        s.validate().unwrap();
        // round-trip JSON (settings.json)
        let j = serde_json::to_string(&s).unwrap();
        let back: Settings = serde_json::from_str(&j).unwrap();
        assert_eq!(back.home.quick_actions, s.home.quick_actions);
        // an old settings.json without the `home` field still loads (serde default)
        let mut v = serde_json::to_value(&s).unwrap();
        v.as_object_mut().unwrap().remove("home");
        let old: Settings = serde_json::from_value(v).unwrap();
        assert!(old.home.quick_actions.is_empty());
        // more than 3 actions rejected
        s.home.quick_actions = vec![
            "source:a".into(),
            "source:b".into(),
            "source:c".into(),
            "source:d".into(),
        ];
        assert!(s.validate().is_err());
        // unknown prefix or empty id rejected
        s.home.quick_actions = vec!["bogus:x".into()];
        assert!(s.validate().is_err());
        s.home.quick_actions = vec!["source:".into()];
        assert!(s.validate().is_err());
    }

    #[test]
    fn validation_camilla() {
        let mut s = Settings::default();
        // valid defaults
        s.validate().unwrap();
        // invalid websocket URL
        for bad in [
            "",
            "http://127.0.0.1:1234",
            "ws://",
            "ws://ho st:1234",
            "ws",
        ] {
            s.camilla.ws_url = bad.into();
            assert!(s.validate().is_err(), "{bad:?} devrait être refusé");
        }
        s.camilla.ws_url = "ws://127.0.0.1:1234".into();
        s.camilla.ws_url = "wss://dsp.local:1234".into();
        s.validate().unwrap();
        s.camilla.ws_url = "ws://127.0.0.1:1234".into();
        // capture_device required outside websocket mode
        s.camilla.capture_device = "  ".into();
        assert!(s.validate().is_err());
        s.camilla.mode = CamillaMode::Websocket;
        s.validate().unwrap(); // empty tolerated in websocket mode
        s.camilla.mode = CamillaMode::Pipe;
        assert!(s.validate().is_err());
        s.camilla.capture_device = "/tmp/camilla.fifo".into();
        s.validate().unwrap();
        // bounded profile
        s.camilla.profile = Some("x".repeat(129));
        assert!(s.validate().is_err());
        s.camilla.profile = Some("correction-salon.yml".into());
        s.validate().unwrap();
        // serialization: camilla section missing from an old TOML -> default
        let old: Settings = toml::from_str("[playback]\nmax_volume = 80\n").unwrap();
        assert!(!old.camilla.enabled);
        assert_eq!(old.camilla.ws_url, "ws://127.0.0.1:1234");
    }

    #[test]
    fn spotify_validation() {
        let mut s = Settings::default();
        s.spotify.enabled = true;
        // enabled but no account provided
        assert!(s.validate().is_err());
        s.spotify.username = "user".into();
        s.spotify.password = "secret".into();
        s.validate().unwrap();
        // bitrate not allowed
        s.spotify.bitrate = 128;
        assert!(s.validate().is_err());
        s.spotify.bitrate = 96;
        // credentials_path alone is enough
        s.spotify.username.clear();
        s.spotify.credentials_path = "/tmp/credentials.json".into();
        s.validate().unwrap();
    }

    #[test]
    fn validation_automix() {
        let mut s = Settings::default();
        s.playback.automix = true;
        s.playback.automix_max_secs = 12;
        s.validate().unwrap();
        s.playback.automix_max_secs = 13;
        assert!(s.validate().is_err());
        s.playback.automix_max_secs = 0;
        s.validate().unwrap();
    }

    #[test]
    fn parse_hhmm_valide_et_invalide() {
        assert_eq!(parse_hhmm("07:30"), Some((7, 30)));
        assert_eq!(parse_hhmm("23:59"), Some((23, 59)));
        assert_eq!(parse_hhmm("00:00"), Some((0, 0)));
        assert_eq!(parse_hhmm("7:05"), Some((7, 5)));
        for bad in ["", "7", "24:00", "12:60", "ab:cd", "1:2:3", "-1:00"] {
            assert!(parse_hhmm(bad).is_none(), "{bad:?} devrait être refusé");
        }
    }

    #[test]
    fn validation_sleep_timer() {
        let mut s = Settings::default();
        s.playback.sleep_timer = Some(0);
        assert!(s.validate().is_err());
        s.playback.sleep_timer = Some(481);
        assert!(s.validate().is_err());
        s.playback.sleep_timer = Some(60);
        s.validate().unwrap();
        s.playback.sleep_timer = None;
        s.validate().unwrap();
    }

    #[test]
    fn validation_wake_time() {
        let mut s = Settings::default();
        s.playback.wake_time = Some("25:00".into());
        assert!(s.validate().is_err());
        s.playback.wake_time = Some("matin".into());
        assert!(s.validate().is_err());
        s.playback.wake_time = Some("06:45".into());
        s.validate().unwrap();
    }

    #[test]
    fn validation_eq() {
        let mut s = Settings::default();
        s.playback.eq.enabled = true;
        s.playback.eq.bands[5].gain_db = 6.0;
        s.validate().unwrap();
        s.playback.eq.bands[5].gain_db = 21.0;
        assert!(s.validate().is_err());
        s.playback.eq.bands[5].gain_db = f32::NAN;
        assert!(s.validate().is_err());
        s.playback.eq.bands[5].gain_db = 0.0;
        s.playback.eq.bands[0].freq_hz = 10;
        assert!(s.validate().is_err());
        s.playback.eq.bands[0].freq_hz = 31;
        s.playback.eq.bands = (0..33)
            .map(|i| EqBand {
                freq_hz: 1000 + i as u32,
                gain_db: 0.0,
            })
            .collect();
        assert!(s.validate().is_err());
    }

    #[test]
    fn validation_max_volume() {
        let mut s = Settings::default();
        s.playback.max_volume = 0;
        assert!(s.validate().is_err());
        s.playback.max_volume = 101;
        assert!(s.validate().is_err());
        s.playback.max_volume = 50;
        s.validate().unwrap();
    }

    #[test]
    fn validation_theme_et_language() {
        let mut s = Settings::default();
        assert_eq!(s.appearance.theme, "dark");
        assert_eq!(s.appearance.language, "fr");
        for ok in ["dark", "light", "system", "aurora", "mon-theme-2"] {
            s.appearance.theme = ok.into();
            s.validate().unwrap();
        }
        for bad in ["", "Aurora", "../etc", "thème", "a b", &"x".repeat(65)] {
            s.appearance.theme = bad.into();
            assert!(s.validate().is_err(), "{bad} devrait être refusé");
        }
        s.appearance.theme = "dark".into();
        for ok in ["fr", "en", "de", "pt-BR", "zh-CN"] {
            s.appearance.language = ok.into();
            s.validate().unwrap();
        }
        for bad in ["", "fr!", "french", "fr-FR-extra", "FR"] {
            s.appearance.language = bad.into();
            assert!(s.validate().is_err(), "{bad} devrait être refusé");
        }
    }

    #[test]
    fn validation_accent() {
        let mut s = Settings::default();
        for bad in ["1ED760", "#1ED76", "#GGGGGG", "red", "#1ed7600"] {
            s.appearance.accent = bad.into();
            assert!(s.validate().is_err(), "{bad} devrait être refusé");
        }
        s.appearance.accent = "#ff8800".into();
        s.validate().unwrap();
    }

    #[test]
    fn validation_device_name() {
        let mut s = Settings::default();
        s.system.device_name = "  ".into();
        assert!(s.validate().is_err());
        s.system.device_name = "x".repeat(65);
        assert!(s.validate().is_err());
        s.system.device_name = " salon ".into();
        s.validate().unwrap();
    }

    #[test]
    fn serde_roundtrip_et_defaut_partiel() {
        let s = Settings::default();
        let txt = toml::to_string_pretty(&s).unwrap();
        let back: Settings = toml::from_str(&txt).unwrap();
        assert_eq!(s, back);
        // a partial TOML (e.g. just max_volume) is completed with defaults
        let partial: Settings = toml::from_str("[playback]\nmax_volume = 80\n").unwrap();
        assert_eq!(partial.playback.max_volume, 80);
        assert_eq!(partial.appearance.theme, "dark");
        assert_eq!(partial.playback.volume_mode, VolumeMode::Software);
    }

    #[test]
    fn hardware_default_vide() {
        let s = Settings::default();
        assert_eq!(s.hardware.gpio_chip, "gpiochip0");
        assert!(s.hardware.gpio_buttons.is_empty());
        assert_eq!(s.hardware.lirc_socket, "/run/lirc/lircd");
        assert!(s.hardware.ir_keys.is_empty());
        s.validate().unwrap();
        // an existing settings.json without a hardware section still loads
        let old: Settings = serde_json::from_str("{}").unwrap();
        assert!(old.hardware.gpio_buttons.is_empty());
    }

    #[test]
    fn hardware_serde_roundtrip() {
        let toml_txt = r#"
            [hardware]
            gpio_chip = "gpiochip4"
            lirc_socket = "/run/lirc/lircd0"
            [[hardware.gpio_buttons]]
            pin = 17
            action = "play_pause"
            pull = "up"
            [[hardware.gpio_buttons]]
            pin = 27
            action = "next"
            [[hardware.ir_keys]]
            key = "KEY_PLAY"
            action = "play"
            [[hardware.ir_keys]]
            key = "KEY_VOLUMEUP"
            action = "volume_up"
        "#;
        let s: Settings = toml::from_str(toml_txt).unwrap();
        assert_eq!(s.hardware.gpio_chip, "gpiochip4");
        assert_eq!(s.hardware.gpio_buttons.len(), 2);
        assert_eq!(s.hardware.gpio_buttons[0].pin, 17);
        assert_eq!(s.hardware.gpio_buttons[0].action, RemoteAction::PlayPause);
        assert_eq!(s.hardware.gpio_buttons[0].pull, GpioPull::Up);
        assert_eq!(s.hardware.gpio_buttons[1].pull, GpioPull::Up); // default
        assert_eq!(s.hardware.ir_keys[1].action.as_str(), "volume_up");
        let back: Settings = toml::from_str(&toml::to_string_pretty(&s).unwrap()).unwrap();
        assert_eq!(s.hardware, back.hardware);
        // JSON too (settings.json)
        let j = serde_json::to_string(&s.hardware).unwrap();
        let back: HardwareSettings = serde_json::from_str(&j).unwrap();
        assert_eq!(s.hardware, back);
    }
}
