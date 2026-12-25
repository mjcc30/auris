//! What the "Music apps" settings show about the servers other apps connect
//! to (`GET /api/music-apps`, #1087).

use serde::{Deserialize, Serialize};

/// Port of the MPD server when config.toml names none.
pub const DEFAULT_MPD_PORT: u16 = 6600;

/// Why the MPD server does not listen although it is switched on.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum MpdError {
    /// Another program listens on the port.
    PortInUse,
    /// The system refused the port for another reason: see the log.
    Unavailable,
}

impl From<std::io::ErrorKind> for MpdError {
    fn from(kind: std::io::ErrorKind) -> Self {
        match kind {
            std::io::ErrorKind::AddrInUse => MpdError::PortInUse,
            _ => MpdError::Unavailable,
        }
    }
}

/// State of the MPD server.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct MpdStatus {
    /// Port it listens on, or would.
    pub port: u16,
    pub listening: bool,
    pub error: Option<MpdError>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct MusicApps {
    /// Address of the server on the local network, for a browser that reached
    /// Auris through a loopback address.
    pub lan_address: String,
    /// Port the web server listens on, whatever a proxy shows the browser.
    pub web_port: u16,
    pub mpd: MpdStatus,
}

#[cfg(test)]
mod tests {
    use std::io::ErrorKind;

    use super::*;

    #[test]
    fn only_a_used_address_is_a_taken_port() {
        assert_eq!(MpdError::from(ErrorKind::AddrInUse), MpdError::PortInUse);
        assert_eq!(
            MpdError::from(ErrorKind::PermissionDenied),
            MpdError::Unavailable
        );
    }
}
