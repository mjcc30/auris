//! Configuration: TOML file in the data-dir + env overrides (AURIS_*).

use std::path::PathBuf;

use auris_core::{Settings, Source};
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
    /// Update channel (#201): "nightly" (rolling prerelease, default) or "stable" (v* tags).
    pub update_channel: String,
    /// Configured music sources (local, SMB, ...).
    pub sources: Vec<Source>,
    /// Application settings (Settings menu, Volumio Nova style).
    pub settings: Settings,
    /// Allow rebooting/shutting down the machine from the UI (POST /api/system/reboot|shutdown).
    pub power_control: bool,
    /// MPD server port (third-party clients: Cantata, Mpdroid, MALP…). 0 = disabled.
    pub mpd_port: u16,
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
            update_channel: "nightly".into(),
            sources: Vec::new(),
            settings: Settings::default(),
            power_control: true, // #534: on by default, `power_control = false` opts out
            mpd_port: 6600,
        }
    }
}

/// Default data-dir (`~/.local/share/auris`), shared with main for logs.
pub fn default_data_dir() -> PathBuf {
    dirs::data_dir()
        .unwrap_or_else(|| PathBuf::from("."))
        .join("auris")
}

impl AppConfig {
    /// Effective data directory (config > env > ~/.local/share/auris).
    pub fn resolve_data_dir(&self) -> PathBuf {
        if let Some(d) = &self.data_dir {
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

    /// Loads the config from `<data_dir>/config.toml` if present, then applies
    /// the environment overrides.
    pub fn load(data_dir_override: Option<PathBuf>) -> Self {
        let mut cfg = AppConfig::default();
        if let Some(d) = data_dir_override {
            cfg.data_dir = Some(d);
        }
        let path = cfg.config_path();
        if path.exists() {
            match std::fs::read_to_string(&path) {
                Ok(content) => match toml::from_str::<AppConfig>(&content) {
                    Ok(loaded) => {
                        // the data_dir from the file is only used when explicit
                        let mut merged = loaded;
                        if merged.data_dir.is_none() {
                            merged.data_dir = cfg.data_dir.clone();
                        }
                        cfg = merged;
                    }
                    Err(e) => {
                        eprintln!(
                            "config invalide ({}): {e} — config par defaut utilisee",
                            path.display()
                        );
                    }
                },
                Err(e) => eprintln!("lecture config {}: {e}", path.display()),
            }
        }
        // env overrides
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
        cfg
    }

    /// Writes the current config (so the user can edit it).
    pub fn save(&self) -> std::io::Result<()> {
        let dir = self.resolve_data_dir();
        std::fs::create_dir_all(&dir)?;
        let content =
            toml::to_string_pretty(self).map_err(|e| std::io::Error::other(e.to_string()))?;
        auris_core::write_atomic(&self.config_path(), content.as_bytes())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tmp(tag: &str) -> PathBuf {
        let nanos = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        std::env::temp_dir().join(format!("auris-cfg-{tag}-{}-{nanos}", std::process::id()))
    }

    #[test]
    fn defauts_sains() {
        let c = AppConfig::default();
        assert_eq!(c.port, 3000);
        assert_eq!(c.host, "0.0.0.0");
        assert_eq!(c.volume, 80);
        assert!(c.auto_update);
        assert_eq!(c.repo_owner, "mjcc30");
        assert_eq!(c.repo_name, "auris");
        assert_eq!(c.update_channel, "nightly");
        assert!(c.sources.is_empty());
    }

    #[test]
    fn save_puis_load_roundtrip() {
        let dir = tmp("rt");
        let mut c = AppConfig {
            data_dir: Some(dir.clone()),
            port: 8080,
            ..Default::default()
        };
        c.sources
            .push(auris_core::Source::new_local("nas", "/mnt/nas"));
        c.audio_device = Some("Casque (iBasso DC03 Pro)".to_string());
        c.output_mode = Some("local".to_string());
        c.save().unwrap();
        assert!(dir.join("config.toml").exists());

        let loaded = AppConfig::load(Some(dir.clone()));
        assert_eq!(loaded.port, 8080);
        assert_eq!(loaded.sources.len(), 1);
        assert_eq!(
            loaded.audio_device.as_deref(),
            Some("Casque (iBasso DC03 Pro)")
        );
        assert_eq!(loaded.output_mode.as_deref(), Some("local"));
        assert!(matches!(
            &loaded.sources[0].kind,
            auris_core::SourceKind::Local { path } if path == "/mnt/nas"
        ));
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn save_interrompu_garde_l_ancien_fichier_597() {
        let dir = tmp("atomic");
        let mut c = AppConfig {
            data_dir: Some(dir.clone()),
            ..Default::default()
        };
        c.save().unwrap();
        // a hard link sees any in-place write: what an interrupted save would truncate
        let old = dir.join("old.toml");
        std::fs::hard_link(c.config_path(), &old).unwrap();
        let before = std::fs::read(&old).unwrap();
        c.port = 8080;
        c.save().unwrap();
        assert!(
            std::fs::read(&old).unwrap() == before,
            "old file rewritten in place"
        );
        assert_eq!(AppConfig::load(Some(dir.clone())).port, 8080);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn power_control_actif_par_defaut_534() {
        // #534: reboot/shutdown from the UI enabled out of the box
        assert!(AppConfig::default().power_control);
        // an existing config.toml without the key gets the new default too
        let parsed: AppConfig = toml::from_str("").unwrap();
        assert!(parsed.power_control);
        // explicit opt-out is still respected
        let off: AppConfig = toml::from_str("power_control = false").unwrap();
        assert!(!off.power_control);
    }

    #[test]
    fn load_sans_fichier_et_env() {
        // single test: env vars are shared between parallel tests
        let dir = tmp("empty");
        let c = AppConfig::load(Some(dir.clone()));
        assert_eq!(c.port, 3000);
        assert_eq!(c.resolve_data_dir(), dir);

        let dir2 = tmp("env");
        unsafe { std::env::set_var("AURIS_DATA_DIR", &dir2) };
        let c = AppConfig::default();
        assert_eq!(c.resolve_data_dir(), dir2);
        unsafe { std::env::remove_var("AURIS_DATA_DIR") };
    }
}
