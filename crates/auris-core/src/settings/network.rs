//! Network settings.

use serde::{Deserialize, Serialize};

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
