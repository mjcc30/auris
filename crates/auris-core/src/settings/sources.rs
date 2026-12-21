//! Source settings.

use serde::{Deserialize, Serialize};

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
