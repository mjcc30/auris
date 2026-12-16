//! Configuration: TOML file in the data-dir + env overrides (AURIS_*).

use std::path::{Path, PathBuf};

use auris_core::{OutputMode, Settings, Source};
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
            update_channel: "nightly".into(),
            sources: Vec::new(),
            settings: Settings::default(),
            power_control: true, // #534: on by default, `power_control = false` opts out
            mpd_port: 6600,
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

    /// Loads `<data_dir>/config.toml`, or the defaults if there is none. This is
    /// the copy that may be saved: see [`Self::apply_env`] for the running one.
    /// A file that exists but cannot be read is an error, so that the defaults
    /// never overwrite it (#598).
    pub fn load(data_dir_override: Option<PathBuf>) -> anyhow::Result<Self> {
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
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(cfg),
            Err(e) => return Err(unreadable(e.to_string())),
        };
        // empty is valid TOML, but it is what a power cut leaves behind
        if content.trim().is_empty() {
            return Err(unreadable("fichier vide".into()));
        }
        // not `{e}`: it quotes the faulty line, which may hold a password
        let loaded: AppConfig = toml::from_str(&content).map_err(|e| {
            let end = e.span().map_or(0, |s| s.start);
            let line = content.as_bytes()[..end]
                .iter()
                .filter(|&&b| b == b'\n')
                .count()
                + 1;
            unreadable(format!("ligne {line} : {}", e.message()))
        })?;
        Ok(AppConfig {
            location: cfg.location.take(),
            ..loaded
        })
    }

    /// Read-modify-write of `<data_dir>/config.toml`, serialized across all
    /// persistence sinks via a shared mutex (#599).
    /// Nothing is written when the file cannot be read.
    pub fn update(data_dir: &Path, change: impl FnOnce(&mut Self)) -> anyhow::Result<()> {
        static LOCK: std::sync::Mutex<()> = std::sync::Mutex::new(());
        let _guard = LOCK.lock().unwrap_or_else(|e| e.into_inner());
        let mut cfg = Self::load(Some(data_dir.to_path_buf()))?;
        change(&mut cfg);
        // not `save()`: the file's own `data_dir` must not redirect the write
        Ok(cfg.save_to(data_dir)?)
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

        let loaded = AppConfig::load(Some(dir.clone())).unwrap();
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
        assert_eq!(AppConfig::load(Some(dir.clone())).unwrap().port, 8080);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn fichier_illisible_jamais_ecrase_598() {
        let dir = tmp("broken");
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("config.toml");
        let canary = "s3cr";
        let truncated = format!("port = 3000\n[[sources]]\n{} = \"{canary}", "password");
        // truncated mid-string, emptied by a power cut, not UTF-8
        for broken in [truncated.as_bytes(), b"", b"\xff\xfe"] {
            std::fs::write(&path, broken).unwrap();
            let err = AppConfig::load(Some(dir.clone())).unwrap_err();
            let msg = format!("{err:#}");
            assert!(msg.contains("config.toml"), "{msg}");
            // no excerpt of the file in logs: it may hold passwords
            assert!(!msg.contains(canary), "{msg}");
            assert!(AppConfig::update(&dir, |c| c.volume = 1).is_err());
            assert_eq!(std::fs::read(&path).unwrap(), broken);
        }
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn update_ecrit_le_fichier_lu_598() {
        let dir = tmp("update-dir");
        let other = tmp("update-other");
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("config.toml");
        // a config restored from another machine may name another data_dir
        let line = format!("data_dir = '{}'\n", other.display());
        std::fs::write(&path, line).unwrap();
        AppConfig::update(&dir, |c| c.volume = 1).unwrap();
        let raw = std::fs::read_to_string(&path).unwrap();
        assert!(raw.contains("volume = 1"), "{raw}");
        assert!(!other.join("config.toml").exists());
        let loaded = AppConfig::load(Some(dir.clone())).unwrap();
        assert_eq!(loaded.data_dir, Some(other.clone()));
        let _ = std::fs::remove_dir_all(&dir);
        let _ = std::fs::remove_dir_all(&other);
    }

    #[test]
    fn sortie_surchargee_non_persistee_598() {
        let mut c = AppConfig {
            audio_device: Some("file".into()),
            ..Default::default()
        };
        let local = auris_core::OutputMode::Local;
        c.set_output(Some("env".into()), local, Some("env"));
        assert_eq!(c.audio_device.as_deref(), Some("file"));
        c.set_output(Some("chosen".into()), local, Some("env"));
        assert_eq!(c.audio_device.as_deref(), Some("chosen"));
        c.set_output(None, local, None);
        assert_eq!(c.audio_device, None);
    }

    #[test]
    fn mises_a_jour_concurrentes_aucune_perdue_599() {
        use std::sync::atomic::{AtomicBool, Ordering};
        use std::sync::{Arc, mpsc};
        use std::time::Duration;

        let dir = tmp("concurrent");
        std::fs::create_dir_all(&dir).unwrap();
        AppConfig::update(&dir, |_| {}).unwrap();

        let (entered_tx, entered_rx) = mpsc::channel();
        let (proceed_tx, proceed_rx) = mpsc::channel();
        let (t2_done_tx, t2_done_rx) = mpsc::channel();
        let t2_started = Arc::new(AtomicBool::new(false));

        let d1 = dir.clone();
        let h1 = std::thread::spawn(move || {
            AppConfig::update(&d1, |c| {
                entered_tx.send(()).unwrap();
                proceed_rx.recv().unwrap();
                c.volume = 42;
            })
            .unwrap();
        });

        entered_rx.recv().unwrap();

        let d2 = dir.clone();
        let started2 = t2_started.clone();
        let h2 = std::thread::spawn(move || {
            started2.store(true, Ordering::SeqCst);
            AppConfig::update(&d2, |c| {
                c.port = 9999;
                t2_done_tx.send(()).unwrap();
            })
            .unwrap();
        });

        while !t2_started.load(Ordering::SeqCst) {
            std::thread::yield_now();
        }
        std::thread::sleep(Duration::from_millis(30));
        assert!(
            t2_done_rx.try_recv().is_err(),
            "second concurrent update must wait for the first to finish saving"
        );
        proceed_tx.send(()).unwrap();

        h1.join().unwrap();
        h2.join().unwrap();

        let loaded = AppConfig::load(Some(dir.clone())).unwrap();
        assert_eq!(loaded.volume, 42);
        assert_eq!(loaded.port, 9999);

        // Simulate all four persistence sinks racing concurrently on the same config.toml.
        let s1 = std::thread::spawn({
            let d = dir.clone();
            move || {
                AppConfig::update(&d, |c| {
                    c.sources.push(Source::new_local("s1", "/tmp/s1"));
                })
                .unwrap();
            }
        });
        let s2 = std::thread::spawn({
            let d = dir.clone();
            move || {
                AppConfig::update(&d, |c| c.settings.system.device_name = "Salon".into()).unwrap();
            }
        });
        let s3 = std::thread::spawn({
            let d = dir.clone();
            move || {
                AppConfig::update(&d, |c| {
                    c.set_output(Some("DAC".into()), OutputMode::Local, None);
                })
                .unwrap();
            }
        });
        let s4 = std::thread::spawn({
            let d = dir.clone();
            move || {
                AppConfig::update(&d, |c| c.audio_exclusive = false).unwrap();
            }
        });
        for h in [s1, s2, s3, s4] {
            h.join().unwrap();
        }
        let final_cfg = AppConfig::load(Some(dir.clone())).unwrap();
        assert_eq!(final_cfg.sources.len(), 1);
        assert_eq!(final_cfg.settings.system.device_name, "Salon");
        assert_eq!(final_cfg.audio_device.as_deref(), Some("DAC"));
        assert!(!final_cfg.audio_exclusive);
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
        let c = AppConfig::load(Some(dir.clone())).unwrap();
        assert_eq!(c.port, 3000);
        assert_eq!(c.resolve_data_dir(), dir);

        // #598: env overrides live in memory only, never in the file
        unsafe { std::env::set_var("AURIS_PORT", "4321") };
        AppConfig::update(&dir, |c| c.volume = 10).unwrap();
        let mut c = AppConfig::load(Some(dir.clone())).unwrap();
        c.apply_env();
        unsafe { std::env::remove_var("AURIS_PORT") };
        assert_eq!(c.port, 4321);
        let raw = std::fs::read_to_string(dir.join("config.toml")).unwrap();
        assert!(raw.contains("port = 3000"), "{raw}");
        assert!(!raw.contains("data_dir"), "{raw}");
        let _ = std::fs::remove_dir_all(&dir);

        let dir2 = tmp("env");
        unsafe { std::env::set_var("AURIS_DATA_DIR", &dir2) };
        let c = AppConfig::default();
        assert_eq!(c.resolve_data_dir(), dir2);
        unsafe { std::env::remove_var("AURIS_DATA_DIR") };
    }
}
