//! Play queue an app keeps on the server.

use serde::{Deserialize, Serialize};

/// Play queue saved by a Subsonic app, to go on in another one (#1086). It is
/// not `Queue`: Auris never plays it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AppQueue {
    pub track_ids: Vec<String>,
    /// One of `track_ids`; `None` once that track has left the library.
    pub current: Option<String>,
    /// In `current`.
    pub position_ms: u64,
    /// Unix timestamp.
    pub changed_at: i64,
    /// Name the app gives itself.
    pub changed_by: String,
}
