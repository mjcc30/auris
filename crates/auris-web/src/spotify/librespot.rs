//! The librespot program: its version and its command line.

use std::path::{Path, PathBuf};

use auris_core::SpotifySettings;

/// Default backend: rodio on Windows, alsa elsewhere.
pub(super) fn default_backend(cfg: &SpotifySettings) -> String {
    let b = cfg.backend.trim();
    if b.is_empty() {
        if cfg!(windows) {
            "rodio".to_string()
        } else {
            "alsa".to_string()
        }
    } else {
        b.to_string()
    }
}

/// Speaker name shown in the Spotify app.
pub(super) fn device_name(cfg: &SpotifySettings, fallback: &str) -> String {
    let n = cfg.device_name.trim();
    if n.is_empty() {
        fallback.to_string()
    } else {
        n.to_string()
    }
}

/// Builds the librespot command line (unit-testable).
pub(super) fn build_args(
    cfg: &SpotifySettings,
    data_dir: &Path,
    script: &Path,
    fallback_name: &str,
) -> Vec<String> {
    let backend = default_backend(cfg);
    let mut a = vec![
        "--name".to_string(),
        device_name(cfg, fallback_name),
        "--device-type".to_string(),
        "speaker".to_string(),
        "--backend".to_string(),
        backend.clone(),
    ];
    if backend == "alsa" {
        let dev = cfg.alsa_device.trim();
        a.push("--device".to_string());
        a.push(if dev.is_empty() {
            "default".to_string()
        } else {
            dev.to_string()
        });
    }
    a.push("--bitrate".to_string());
    a.push(cfg.bitrate.to_string());
    let cache = if cfg.cache_dir.trim().is_empty() {
        data_dir.join("spotify-cache")
    } else {
        PathBuf::from(cfg.cache_dir.trim())
    };
    a.push("--cache".to_string());
    a.push(cache.to_string_lossy().into_owned());
    a.push("--onevent".to_string());
    a.push(script.to_string_lossy().into_owned());
    let cred = cfg.credentials_path.trim();
    if !cred.is_empty() {
        a.push("--credentials".to_string());
        a.push(cred.to_string());
    } else {
        a.push("--username".to_string());
        a.push(cfg.username.trim().to_string());
        // never the password: other accounts can read a command line, and
        // librespot 0.5 and later refuse to start with one (#991)
    }
    a
}

/// Probes `librespot --version`. Returns (available, version).
pub(super) fn probe_librespot(bin: &str) -> (bool, String) {
    let out = match std::process::Command::new(bin).arg("--version").output() {
        Ok(o) => o,
        Err(_) => return (false, String::new()),
    };
    let text =
        String::from_utf8_lossy(&out.stdout).to_string() + &String::from_utf8_lossy(&out.stderr);
    (out.status.success(), parse_version(&text))
}

/// Extracts the version from a "librespot 0.6.0 (...)" output.
fn parse_version(text: &str) -> String {
    for tok in text.split_whitespace() {
        if tok
            .chars()
            .next()
            .map(|c| c.is_ascii_digit())
            .unwrap_or(false)
        {
            return tok
                .trim_matches(|c: char| !c.is_ascii_alphanumeric() && c != '.')
                .to_string();
        }
    }
    String::new()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn cfg() -> SpotifySettings {
        SpotifySettings {
            enabled: true,
            username: "user".into(),
            password: "pass-word-991".into(),
            ..Default::default()
        }
    }

    // #591: through `cmd /C`, `&` in a name or argument chains a second command.
    #[cfg(windows)]
    #[test]
    fn probe_does_not_go_through_cmd_shell() {
        assert!(!probe_librespot("auris-missing-bin&echo").0);
    }

    #[test]
    fn parse_version_ok() {
        assert_eq!(parse_version("librespot 0.6.0 (abc)"), "0.6.0");
        assert_eq!(parse_version("Version: librespot 0.4.2"), "0.4.2");
        assert_eq!(parse_version("pas de version"), "");
    }

    #[test]
    fn build_args_username_password() {
        let c = cfg();
        let args = build_args(&c, Path::new("/data"), Path::new("/data/ev.sh"), "auris");
        let joined = args.join(" ");
        assert!(joined.contains("--name auris"));
        assert!(joined.contains("--device-type speaker"));
        assert!(joined.contains("--bitrate 320"));
        assert!(joined.contains("--username user"));
        // other accounts can read the command line, and the log shows it (#991)
        assert!(!joined.contains("--password") && !joined.contains(&c.password));
        assert!(joined.contains("--onevent"));
        assert!(joined.contains("ev.sh"));
        assert!(joined.contains("--cache"));
        assert!(joined.contains("spotify-cache"));
        if cfg!(windows) {
            assert!(joined.contains("--backend rodio"));
        } else {
            assert!(joined.contains("--backend alsa"));
            assert!(joined.contains("--device default"));
        }
        assert!(!joined.contains("--credentials"));
    }

    #[test]
    fn build_args_credentials_et_overrides() {
        let mut c = cfg();
        c.username.clear();
        c.password.clear();
        c.credentials_path = "/srv/auris/credentials.json".into();
        c.device_name = "Salon".into();
        c.bitrate = 160;
        c.backend = "alsa".into();
        c.alsa_device = "hw:0,0".into();
        let args = build_args(&c, Path::new("/data"), Path::new("/data/ev.sh"), "auris");
        let joined = args.join(" ");
        assert!(joined.contains("--name Salon"));
        assert!(joined.contains("--credentials /srv/auris/credentials.json"));
        assert!(joined.contains("--bitrate 160"));
        assert!(joined.contains("--device hw:0,0"));
        assert!(!joined.contains("--username"));
    }
}
