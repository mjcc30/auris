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
    /// Order in which a remote track (Spotify link) is looked up on the
    /// sources (#844): ids from [`STREAM_SOURCES`], first = tried first.
    /// Preview-only sources (Deezer, SoundCloud) are never searched.
    pub stream_order: Vec<String>,
}

/// Source kinds searched for a remote track, in the default order: best
/// quality first, archive.org (lossless, free) before YouTube.
pub const STREAM_SOURCES: [&str; 4] = ["qobuz", "tidal", "archive", "youtube"];

impl Default for SourcesSettings {
    fn default() -> Self {
        SourcesSettings {
            metadata_discovery: true,
            health_check: false,
            stream_order: STREAM_SOURCES.iter().map(|k| k.to_string()).collect(),
        }
    }
}

impl SourcesSettings {
    /// `stream_order` made complete: unknown ids and repeats dropped, kinds
    /// left out appended in the default order.
    pub fn effective_stream_order(&self) -> Vec<&'static str> {
        let mut order: Vec<&'static str> = Vec::new();
        for id in &self.stream_order {
            if let Some(k) = STREAM_SOURCES.iter().find(|k| **k == id.as_str())
                && !order.contains(k)
            {
                order.push(k);
            }
        }
        for k in STREAM_SOURCES {
            if !order.contains(&k) {
                order.push(k);
            }
        }
        order
    }

    /// Rejects an id that is not a searchable source kind.
    pub fn validate(&self) -> Result<(), String> {
        match self
            .stream_order
            .iter()
            .find(|id| !STREAM_SOURCES.contains(&id.as_str()))
        {
            Some(id) => Err(format!(
                "sources.stream_order: source inconnue `{id}` ({})",
                STREAM_SOURCES.join(", ")
            )),
            None => Ok(()),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn default_order_is_the_historical_one() {
        let s = SourcesSettings::default();
        assert_eq!(s.effective_stream_order(), STREAM_SOURCES);
        assert!(s.validate().is_ok());
    }

    #[test]
    fn missing_field_deserializes_to_default() {
        let s: SourcesSettings = serde_json::from_str(r#"{"health_check":true}"#).unwrap();
        assert_eq!(s.effective_stream_order(), STREAM_SOURCES);
    }

    #[test]
    fn custom_order_is_completed_and_deduped() {
        let s = SourcesSettings {
            stream_order: vec!["archive".into(), "bogus".into(), "archive".into()],
            ..Default::default()
        };
        assert_eq!(
            s.effective_stream_order(),
            ["archive", "qobuz", "tidal", "youtube"]
        );
    }

    #[test]
    fn unknown_id_is_rejected() {
        let s = SourcesSettings {
            stream_order: vec!["deezer".into()],
            ..Default::default()
        };
        assert!(s.validate().unwrap_err().contains("deezer"));
    }
}
