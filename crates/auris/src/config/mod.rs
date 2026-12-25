//! Configuration: TOML file in the data-dir + env overrides (AURIS_*).

use std::net::SocketAddr;
use std::path::{Path, PathBuf};

use anyhow::Context as _;
use auris_core::{DEFAULT_MPD_PORT, MutexExt, OutputMode, Settings, Source};
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct AppConfig {
    /// Port of the web UI.
    pub port: u16,
    /// Listen address (0.0.0.0 = all interfaces, reachable from the LAN).
    pub host: String,
    /// Data directory (library, config). Override: --data-dir / AURIS_DATA_DIR.
    pub data_dir: Option<PathBuf>,
    /// DAC to use (exact name from /api/audio/devices). None = default.
    pub audio_device: Option<String>,
    /// Persistent output mode: "local" (DAC) or "browser" ("Play here").
    pub output_mode: Option<String>,
    /// WASAPI exclusive (Windows): bit-perfect, the DAC receives the native stream.
    pub audio_exclusive: bool,
    /// Initial volume (0-100).
    pub volume: u8,
    /// Automatic check/update from GitHub.
    pub auto_update: bool,
    pub repo_owner: String,
    pub repo_name: String,
    /// Update channel (#201): "nightly" (rolling prerelease) or "stable" (v* tags).
    /// The default depends on the build (#971).
    pub update_channel: String,
    /// Configured music sources (local, SMB, ...).
    pub sources: Vec<Source>,
    /// Application settings (Settings menu, Volumio Nova style).
    pub settings: Settings,
    /// Allow rebooting/shutting down the machine from the UI (POST /api/system/reboot|shutdown).
    pub power_control: bool,
    /// MPD server port (third-party clients: Cantata, Mpdroid, MALP…).
    /// 0 = disabled; the switch itself is `settings.network.mpd_server` (#1087).
    pub mpd_port: u16,
    /// Directory the config was loaded from. Never written to the file, unlike
    /// `data_dir`, so --data-dir stays an override.
    #[serde(skip)]
    pub location: Option<PathBuf>,
}

impl Default for AppConfig {
    fn default() -> Self {
        AppConfig {
            port: 3000,
            host: "0.0.0.0".into(),
            data_dir: None,
            audio_device: None,
            output_mode: None,
            audio_exclusive: true,
            volume: 80,
            auto_update: true,
            repo_owner: "mjcc30".into(),
            repo_name: "auris".into(),
            update_channel: auris_updater::UpdateChannel::default().as_str().into(),
            sources: Vec::new(),
            settings: Settings::default(),
            power_control: true, // #534: on by default, `power_control = false` opts out
            mpd_port: DEFAULT_MPD_PORT,
            location: None,
        }
    }
}

/// Default data-dir (`~/.local/share/auris`), shared with main for logs.
pub fn default_data_dir() -> PathBuf {
    dirs::data_dir()
        .unwrap_or_else(|| PathBuf::from("."))
        .join("auris")
}

/// Directory config.toml is read from at startup (--data-dir > env > default).
pub(crate) fn start_dir(data_dir: Option<PathBuf>) -> PathBuf {
    data_dir
        .or_else(|| std::env::var_os("AURIS_DATA_DIR").map(PathBuf::from))
        .unwrap_or_else(default_data_dir)
}

/// Serializes every read-modify-write and backup restore of `config.toml` (#599, #702).
static CONFIG_LOCK: std::sync::Mutex<()> = std::sync::Mutex::new(());

impl AppConfig {
    /// Effective data directory (config > --data-dir > env > ~/.local/share/auris).
    pub fn resolve_data_dir(&self) -> PathBuf {
        if let Some(d) = self.data_dir.as_ref().or(self.location.as_ref()) {
            return d.clone();
        }
        if let Ok(d) = std::env::var("AURIS_DATA_DIR") {
            return PathBuf::from(d);
        }
        default_data_dir()
    }

    pub fn config_path(&self) -> PathBuf {
        self.resolve_data_dir().join("config.toml")
    }

    /// Parses `config.toml` text without quoting faulty lines (which may hold secrets).
    fn parse_toml(content: &str) -> Result<Self, String> {
        // empty is valid TOML, but it is what a power cut leaves behind
        if content.trim().is_empty() {
            return Err("fichier vide".into());
        }
        // not `{e}`: it quotes the faulty line, which may hold a password
        toml::from_str(content).map_err(|e| {
            let end = e.span().map_or(0, |s| s.start);
            let line = content.as_bytes()[..end]
                .iter()
                .filter(|&&b| b == b'\n')
                .count()
                + 1;
            format!("ligne {line} : {}", e.message())
        })
    }

    /// Address the web server listens on.
    pub(crate) fn listen_addr(&self) -> anyhow::Result<SocketAddr> {
        format!("{}:{}", self.host, self.port)
            .parse()
            .context("adresse d'écoute invalide (host:port)")
    }

    /// What a file that parses may still get wrong (#896).
    pub(crate) fn validate(&self) -> anyhow::Result<()> {
        self.settings
            .validate()
            .map_err(|e| anyhow::anyhow!("config.toml invalide : {e}"))?;
        self.listen_addr().map(|_| ())
    }

    /// Reads `<data_dir>/config.toml` without writing anything, `None` if
    /// there is no such file.
    pub(crate) fn read(data_dir_override: Option<PathBuf>) -> anyhow::Result<Option<Self>> {
        let mut cfg = AppConfig {
            location: data_dir_override,
            ..Default::default()
        };
        let path = cfg.config_path();
        let unreadable = |why: String| {
            anyhow::anyhow!(
                "config.toml illisible ({}) : {why}. Corrigez ou supprimez ce fichier ; \
                 Auris ne l'écrase pas.",
                path.display()
            )
        };
        let content = match std::fs::read_to_string(&path) {
            Ok(content) => content,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(None),
            Err(e) => return Err(unreadable(e.to_string())),
        };
        let mut loaded = Self::parse_toml(&content).map_err(unreadable)?;
        // #1087: `mpd_port = 0` was the only way to switch MPD off, and still does
        loaded.settings.network.mpd_server &= loaded.mpd_port != 0;
        Ok(Some(AppConfig {
            location: cfg.location.take(),
            ..loaded
        }))
    }

    /// Reads config.toml again for a running server (#896). A missing file is
    /// an error: the defaults would drop every source.
    pub(crate) fn reread(data_dir_override: Option<PathBuf>) -> anyhow::Result<Self> {
        let path = start_dir(data_dir_override.clone()).join("config.toml");
        let mut cfg = Self::read(data_dir_override)?
            .with_context(|| format!("{} introuvable", path.display()))?;
        // in memory only: the next `update` persists it under the lock
        cfg.migrate_spotify_to_source();
        Ok(cfg)
    }

    /// Loads `<data_dir>/config.toml`, or the defaults if there is none. This is
    /// the copy that may be saved: see [`Self::apply_env`] for the running one.
    /// A file that exists but cannot be read is an error, so that the defaults
    /// never overwrite it (#598).
    pub fn load(data_dir_override: Option<PathBuf>) -> anyhow::Result<Self> {
        let Some(mut cfg) = Self::read(data_dir_override.clone())? else {
            return Ok(AppConfig {
                location: data_dir_override,
                ..Default::default()
            });
        };
        // #737: migrate a configured [settings.spotify] section into a Spotify
        // source, so Spotify Connect is configured in Sources like the other
        // services. The migration is persisted so it only happens once.
        if cfg.migrate_spotify_to_source()
            && let Err(e) = cfg.save()
        {
            tracing::warn!("migration Spotify (#737) non persistée: {e}");
        }
        Ok(cfg)
    }

    /// #737: moves a configured `[settings.spotify]` section into a Spotify
    /// source (like `linein`, Spotify Connect is an input that receives audio,
    /// not a catalogue to browse). Returns `true` when a migration happened.
    ///
    /// A section is « configured » when it carries something meaningful:
    /// enabled, a username, a password or a credentials.json path. Default
    /// values (never touched by the user) are left alone.
    fn migrate_spotify_to_source(&mut self) -> bool {
        let sp = self.settings.spotify.clone();
        let configured = sp.enabled
            || !sp.username.trim().is_empty()
            || !sp.password.is_empty()
            || !sp.credentials_path.trim().is_empty();
        if !configured {
            return false;
        }
        // A Spotify source already exists: gap-fill it from the legacy section
        // instead of resetting the section — the credentials would otherwise
        // be dropped silently (#737 review). Conflicts keep the source's value
        // (the canonical location since #737) and are logged.
        if let Some(existing) = self
            .sources
            .iter_mut()
            .find(|s| matches!(&s.kind, auris_core::SourceKind::Spotify { .. }))
        {
            merge_legacy_spotify(existing, &sp);
            self.settings.spotify = auris_core::SpotifySettings::default();
            return true;
        }
        // Same rule as the UI's uniqueId (SourceModal.tsx): "spotify" when the
        // id is free, else "spotify-2", "spotify-3"… A legacy config may
        // already use "spotify" for a source of another kind; with_data_dir
        // dedups by id (last wins), so a collision would silently drop it.
        let mut id = "spotify".to_string();
        let mut n = 2;
        while self.sources.iter().any(|s| s.id == id) {
            id = format!("spotify-{n}");
            n += 1;
        }
        let source = Source {
            id,
            name: "Spotify Connect".to_string(),
            kind: auris_core::SourceKind::Spotify {
                device_name: sp.device_name.clone(),
                username: sp.username.clone(),
                password: sp.password.clone(),
                credentials_path: sp.credentials_path.clone(),
                bitrate: sp.bitrate,
                backend: sp.backend.clone(),
                alsa_device: sp.alsa_device.clone(),
                cache_dir: sp.cache_dir.clone(),
            },
            enabled: sp.enabled,
        };
        self.sources.push(source);
        self.settings.spotify = auris_core::SpotifySettings::default();
        true
    }

    /// Read-modify-write of `<data_dir>/config.toml`, serialized across all
    /// persistence sinks via a shared mutex (#599).
    /// Nothing is written when the file cannot be read.
    pub fn update(data_dir: &Path, change: impl FnOnce(&mut Self)) -> anyhow::Result<()> {
        let _guard = CONFIG_LOCK.lock_or_recover();
        let mut cfg = Self::load(Some(data_dir.to_path_buf()))?;
        change(&mut cfg);
        // not `save()`: the file's own `data_dir` must not redirect the write
        Ok(cfg.save_to(data_dir)?)
    }

    /// Records the settings the API changed. MPD switched on while `mpd_port`
    /// is 0 gets the default port, or the next start would switch it off again.
    pub(crate) fn set_settings(&mut self, settings: &Settings) {
        self.settings = settings.clone();
        self.give_mpd_a_port(settings);
    }

    pub(crate) fn give_mpd_a_port(&mut self, settings: &Settings) {
        if settings.network.mpd_server && self.mpd_port == 0 {
            self.mpd_port = DEFAULT_MPD_PORT;
        }
    }

    /// Validates raw `config.toml` bytes from a backup, copies the existing file
    /// to `config.toml.bak` (aborting on failure), and writes atomically under
    /// the same mutex as [`Self::update`] (#702). `true` when the restored file
    /// switches MPD off with `mpd_port = 0`.
    pub fn restore_toml(data_dir: &Path, bytes: &[u8]) -> anyhow::Result<bool> {
        let content = std::str::from_utf8(bytes)
            .map_err(|e| anyhow::anyhow!("config.toml non UTF-8 : {e}"))?;
        let restored = Self::parse_toml(content)
            .map_err(|why| anyhow::anyhow!("config.toml invalide : {why}"))?;
        let _guard = CONFIG_LOCK.lock_or_recover();
        std::fs::create_dir_all(data_dir)?;
        let dst = data_dir.join("config.toml");
        if dst.exists() {
            std::fs::copy(&dst, data_dir.join("config.toml.bak"))
                .map_err(|e| anyhow::anyhow!("copie config.toml.bak : {e}"))?;
        }
        auris_core::write_atomic(&dst, bytes)?;
        Ok(restored.mpd_port == 0)
    }

    /// Records the audio output, unless the device is the CLI/env override.
    pub fn set_output(
        &mut self,
        device: Option<String>,
        mode: OutputMode,
        override_device: Option<&str>,
    ) {
        if override_device.is_none() || device.as_deref() != override_device {
            self.audio_device = device;
        }
        self.output_mode = Some(mode.as_str().to_string());
    }

    /// Applies the `AURIS_*` overrides. Only for a copy that is never saved.
    pub fn apply_env(&mut self) {
        let cfg = self;
        if let Ok(v) = std::env::var("AURIS_PORT")
            && let Ok(p) = v.parse()
        {
            cfg.port = p;
        }
        if let Ok(v) = std::env::var("AURIS_HOST") {
            cfg.host = v;
        }
        if let Ok(v) = std::env::var("AURIS_DATA_DIR") {
            cfg.data_dir = Some(PathBuf::from(v));
        }
        if let Ok(v) = std::env::var("AURIS_DEVICE") {
            cfg.audio_device = Some(v);
        }
        if let Ok(v) = std::env::var("AURIS_VOLUME")
            && let Ok(n) = v.parse()
        {
            cfg.volume = n;
        }
        if let Ok(v) = std::env::var("AURIS_AUDIO_EXCLUSIVE") {
            cfg.audio_exclusive = matches!(v.as_str(), "1" | "true" | "yes" | "on");
        }
        if let Ok(v) = std::env::var("AURIS_AUTO_UPDATE") {
            cfg.auto_update = matches!(v.as_str(), "1" | "true" | "yes" | "on");
        }
        if let Ok(v) = std::env::var("AURIS_UPDATE_CHANNEL") {
            cfg.update_channel = v;
        }
    }

    /// Writes the current config (so the user can edit it).
    pub fn save(&self) -> std::io::Result<()> {
        self.save_to(&self.resolve_data_dir())
    }

    fn save_to(&self, dir: &Path) -> std::io::Result<()> {
        std::fs::create_dir_all(dir)?;
        let content =
            toml::to_string_pretty(self).map_err(|e| std::io::Error::other(e.to_string()))?;
        auris_core::write_atomic(&dir.join("config.toml"), content.as_bytes())
    }
}

/// #737: gap-fills one Spotify source field from the legacy `[settings.spotify]`
/// section. The legacy value is taken when the source field is at its default
/// (unset) and the legacy one is not; when both are set and differ, the source
/// (canonical since #737) wins and the conflict is reported. Nothing is
/// dropped silently.
fn merge_spotify_field(
    slot: &mut String,
    legacy: &str,
    default: &str,
    field: &'static str,
    filled: &mut Vec<&'static str>,
    conflicts: &mut Vec<&'static str>,
) {
    let cur = slot.trim();
    let leg = legacy.trim();
    let cur_set = !cur.is_empty() && cur != default;
    let leg_set = !leg.is_empty() && leg != default;
    if !cur_set && leg_set {
        *slot = legacy.to_string();
        filled.push(field);
    } else if cur_set && leg_set && cur != leg {
        conflicts.push(field);
    }
}

/// #737: merges a legacy `[settings.spotify]` section into an existing Spotify
/// source (gap-filling, see [`merge_spotify_field`]), logging what was taken
/// and what conflicted.
fn merge_legacy_spotify(source: &mut Source, sp: &auris_core::SpotifySettings) {
    let auris_core::SourceKind::Spotify {
        device_name,
        username,
        password,
        credentials_path,
        bitrate,
        backend,
        alsa_device,
        cache_dir,
    } = &mut source.kind
    else {
        return;
    };
    let mut filled = Vec::new();
    let mut conflicts = Vec::new();
    merge_spotify_field(
        device_name,
        &sp.device_name,
        "",
        "device_name",
        &mut filled,
        &mut conflicts,
    );
    merge_spotify_field(
        username,
        &sp.username,
        "",
        "username",
        &mut filled,
        &mut conflicts,
    );
    merge_spotify_field(
        password,
        &sp.password,
        "",
        "password",
        &mut filled,
        &mut conflicts,
    );
    merge_spotify_field(
        credentials_path,
        &sp.credentials_path,
        "",
        "credentials_path",
        &mut filled,
        &mut conflicts,
    );
    merge_spotify_field(
        backend,
        &sp.backend,
        "",
        "backend",
        &mut filled,
        &mut conflicts,
    );
    merge_spotify_field(
        alsa_device,
        &sp.alsa_device,
        "default",
        "alsa_device",
        &mut filled,
        &mut conflicts,
    );
    merge_spotify_field(
        cache_dir,
        &sp.cache_dir,
        "",
        "cache_dir",
        &mut filled,
        &mut conflicts,
    );
    // bitrate: 320 is the default value, treated as unset like an empty string.
    if *bitrate == 320 && sp.bitrate != 320 {
        *bitrate = sp.bitrate;
        filled.push("bitrate");
    } else if *bitrate != sp.bitrate && sp.bitrate != 320 {
        conflicts.push("bitrate");
    }
    if sp.enabled && !source.enabled {
        conflicts.push("enabled");
    }
    if !filled.is_empty() || !conflicts.is_empty() {
        tracing::warn!(
            "migration Spotify (#737) : [settings.spotify] fusionné dans la source « {} » \
             (repris : {} ; conservés côté source : {})",
            source.name,
            filled.join(", "),
            conflicts.join(", ")
        );
    }
}

/// The `AURIS_*` variables are shared by all the tests of this binary: held
/// for writing by the one that sets them, for reading by those they would upset.
#[cfg(test)]
pub(crate) static TEST_ENV: std::sync::RwLock<()> = std::sync::RwLock::new(());

#[cfg(test)]
mod channel_tests;
#[cfg(test)]
mod mpd_tests;
#[cfg(test)]
mod tests;
