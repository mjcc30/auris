//! Network settings.

use serde::{Deserialize, Serialize};

/// Network settings: hostname, and one switch for each server other apps
/// connect to (#1087).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct NetworkSettings {
    /// Desired hostname (applied on a best-effort basis per OS, Linux only).
    pub hostname: Option<String>,
    /// DLNA speaker (UPnP MediaRenderer): Auris advertises an AVTransport +
    /// RenderingControl over SSDP to receive pushed content (#35).
    pub dlna_renderer: bool,
    /// Subsonic API (`/rest`).
    pub subsonic_server: bool,
    /// MPD server. Its port is `mpd_port` in config.toml, outside these
    /// settings; `mpd_port = 0` also switches it off.
    pub mpd_server: bool,
}

impl Default for NetworkSettings {
    fn default() -> Self {
        NetworkSettings {
            hostname: None,
            dlna_renderer: true,
            subsonic_server: true,
            mpd_server: true,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn settings_saved_before_the_switches_keep_both_servers_on() {
        let old: NetworkSettings =
            serde_json::from_str(r#"{"hostname":null,"dlna_renderer":false}"#).unwrap();
        assert!(!old.dlna_renderer);
        assert!(old.subsonic_server && old.mpd_server);
    }
}
