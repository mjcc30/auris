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
    /// Track tags known by the source without opening the file (cloud
    /// catalogues): played tracks keep them instead of the display name (#714).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub meta: Option<EntryMeta>,
}

/// Track tags carried by a browse entry.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct EntryMeta {
    pub title: String,
    pub artist: String,
    pub album: String,
    pub duration_secs: Option<f64>,
    pub track_number: Option<u32>,
    pub year: Option<u32>,
    /// Page of the track on the source's own site.
    pub external_url: Option<String>,
}
