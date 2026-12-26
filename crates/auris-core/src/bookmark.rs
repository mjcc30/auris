//! Position an app keeps in a song.

use serde::{Deserialize, Serialize};

/// Bookmark of a Subsonic app (#1086): one per track.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Bookmark {
    pub track_id: String,
    pub position_ms: u64,
    #[serde(default)]
    pub comment: String,
    /// Unix timestamp.
    pub created_at: i64,
    pub changed_at: i64,
}
