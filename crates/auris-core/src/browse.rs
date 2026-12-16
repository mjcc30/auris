//! Entries listed by a source (folder or file).

use serde::{Deserialize, Serialize};

use crate::AudioFormat;

/// Navigation entry in a source (folder or file).
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct BrowseEntry {
    pub name: String,
    pub uri: String,
    pub is_dir: bool,
    pub size: Option<u64>,
    pub format: Option<AudioFormat>,
    pub is_audio: bool,
}
