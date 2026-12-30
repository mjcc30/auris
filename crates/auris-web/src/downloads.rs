//! Offline downloads — #116.
//!
//! Copies a track from a remote source (Internet Archive, Jamendo, Deezer
//! 30 s, YouTube/yt-dlp, SMB, HTTP…) to the "Downloads" subfolder
//! of the first local source, then library rescan: the track
//! becomes playable offline. Embedded metadata is preserved
//! (byte copy) and the file name comes from the track metadata.
//!
//! Jobs are persisted in `<data-dir>/downloads.json` and resumed on
//! restart (an `active` job falls back to `queued`, the `.part` file is
//! written again from the start). One download at a time, progress via
//! polling via `GET /api/downloads`.

use serde::{Deserialize, Serialize};

mod api;
mod hub;
mod paths;
mod worker;

pub(crate) use api::router;
pub use api::{
    ActionBody, EnqueueBody, delete_job, get_list, job_from_track, post_action, post_enqueue,
};
pub use hub::DownloadsHub;
pub(crate) use paths::{create_below, require_folder};
pub use paths::{local_downloads_root, sanitize_file_name};
pub use worker::spawn_worker;

/// "Downloads" subfolder created in the first local source.
pub const DOWNLOADS_SUBDIR: &str = "Téléchargements";

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum JobStatus {
    Queued,
    Active,
    Paused,
    Done,
    Error,
    Cancelled,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DownloadJob {
    pub id: String,
    pub uri: String,
    pub source_id: String,
    pub title: String,
    pub artist: String,
    pub album: String,
    pub file_name: String,
    pub status: JobStatus,
    pub total_bytes: Option<u64>,
    pub done_bytes: u64,
    pub error: Option<String>,
    pub created_at: i64,
    pub finished_at: Option<i64>,
}

impl DownloadJob {
    pub fn progress(&self) -> Option<f64> {
        match self.total_bytes {
            Some(t) if t > 0 => Some((self.done_bytes as f64 / t as f64 * 100.0).min(100.0)),
            _ => None,
        }
    }
}

#[derive(Debug, Serialize, Deserialize, Default)]
struct Persisted {
    #[serde(default)]
    jobs: Vec<DownloadJob>,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn progress_bounds() {
        let mut j = DownloadJob {
            id: "x".into(),
            uri: "u".into(),
            source_id: "s".into(),
            title: "t".into(),
            artist: "a".into(),
            album: "".into(),
            file_name: "f.mp3".into(),
            status: JobStatus::Active,
            total_bytes: Some(200),
            done_bytes: 100,
            error: None,
            created_at: 0,
            finished_at: None,
        };
        assert_eq!(j.progress(), Some(50.0));
        j.done_bytes = 999;
        assert_eq!(j.progress(), Some(100.0));
        j.total_bytes = None;
        assert_eq!(j.progress(), None);
    }
}
