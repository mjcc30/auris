//! Playlists and the rules of smart playlists.

use serde::{Deserialize, Serialize};

/// A playlist (saved queue).
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Playlist {
    pub id: String,
    pub name: String,
    pub track_ids: Vec<String>,
    pub created_at: i64,
    /// Last change of the name, the tracks or the rules; absent from older
    /// playlists.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub changed_at: Option<i64>,
    /// Smart playlist rules (#98): when present, `track_ids` is ignored at
    /// playback and the list is evaluated dynamically against the library.
    /// `default` for older sled playlists.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub rules: Option<SmartRules>,
}

/// Field of a smart playlist rule (#98).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SmartField {
    Title,
    Artist,
    Album,
    AlbumArtist,
    Genre,
    Year,
    DurationSecs,
    TrackNumber,
    /// Format kind (`pcm`, `dsd`) as a string.
    Format,
    BitDepth,
    SampleRate,
    Source,
    HasCover,
}

/// Operator of a smart playlist rule (#98).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SmartOp {
    Eq,
    Ne,
    Contains,
    Gt,
    Lt,
    Gte,
    Lte,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct SmartRule {
    pub field: SmartField,
    pub op: SmartOp,
    /// Comparison value: string (eq/ne/contains, case-insensitive),
    /// number (gt/lt/gte/lte/eq/ne), or boolean (has_cover).
    pub value: serde_json::Value,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct SmartSort {
    pub field: SmartField,
    pub desc: bool,
}

/// Rules of a JRiver-style smart playlist (#98): e.g. genre=Jazz AND year>1980.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct SmartRules {
    /// true = all rules must match (AND), false = at least one (OR).
    #[serde(default = "smart_default_match_all")]
    pub match_all: bool,
    pub rules: Vec<SmartRule>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub sort: Option<SmartSort>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub limit: Option<usize>,
}

fn smart_default_match_all() -> bool {
    true
}
