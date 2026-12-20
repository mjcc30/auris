//! Copies of a streaming track found on the sources, and the local memory of
//! the copy the user chose (#832). Nothing leaves this machine: the memory is
//! a `spotify:track:<id>` -> source URI table in the library database.

use serde::{Deserialize, Serialize};

use crate::Result;

/// One copy of a Spotify track found on a source (`GET /api/spotify/candidates`).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct MatchCandidate {
    pub source_id: String,
    pub source_name: String,
    /// URI to play, e.g. `src://yt/video/<id>`.
    pub uri: String,
    pub title: String,
    pub duration_secs: Option<f64>,
    /// Gap with the Spotify duration in seconds, when both are known.
    pub duration_gap_secs: Option<f64>,
    /// Passes the automatic matching rules (title, artist, duration, version).
    pub accepted: bool,
    /// Is the copy the user chose for this track.
    pub chosen: bool,
}

/// Body of `PUT /api/spotify/match`: play `chosen` for the track `uri`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct MatchChoice {
    /// `spotify:track:<id>` (or its open.spotify.com link).
    pub uri: String,
    pub chosen: String,
}

/// Store of the chosen copies, keyed by `spotify:track:<id>`. Implemented by
/// the library (sled tree `match_overrides`) and handed to the sources.
pub trait MatchOverrides: Send + Sync {
    fn get(&self, key: &str) -> Option<String>;
    fn set(&self, key: &str, chosen: &str) -> Result<()>;
    /// `true` when a choice was forgotten.
    fn remove(&self, key: &str) -> Result<bool>;
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn candidate_and_choice_keep_their_json_names() {
        let c = MatchCandidate {
            source_id: "yt".into(),
            source_name: "YouTube".into(),
            uri: "src://yt/video/abc".into(),
            title: "Rick Astley - Never Gonna Give You Up".into(),
            duration_secs: Some(214.0),
            duration_gap_secs: Some(1.0),
            accepted: true,
            chosen: false,
        };
        let v = serde_json::to_value(&c).unwrap();
        for key in [
            "source_id",
            "source_name",
            "uri",
            "title",
            "duration_secs",
            "duration_gap_secs",
            "accepted",
            "chosen",
        ] {
            assert!(v.get(key).is_some(), "{key} missing in {v}");
        }
        let choice: MatchChoice = serde_json::from_value(
            serde_json::json!({"uri": "spotify:track:x", "chosen": "src://a/b"}),
        )
        .unwrap();
        assert_eq!(choice.chosen, "src://a/b");
    }
}
