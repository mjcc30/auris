//! ReplayGain of a track (#1090).

use serde::{Deserialize, Serialize};

/// What the tags of a file say of its loudness: gains in dB, peaks as a part
/// of full scale. For the apps: the player of Auris measures its own.
#[derive(Debug, Clone, Copy, Default, PartialEq, Serialize, Deserialize)]
pub struct ReplayGain {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub track_gain: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub album_gain: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub track_peak: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub album_peak: Option<f64>,
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::Track;

    #[test]
    fn an_older_index_loads_and_a_track_without_gains_is_unchanged() {
        let mut t = Track::new("src://l/a.flac".into(), "l".into());
        let old = serde_json::to_string(&t).unwrap();
        assert!(!old.contains("replay_gain"), "{old}");
        assert_eq!(
            serde_json::from_str::<Track>(&old).unwrap().replay_gain,
            None
        );

        t.replay_gain = Some(ReplayGain {
            track_gain: Some(-7.32),
            ..Default::default()
        });
        let new = serde_json::to_string(&t).unwrap();
        assert!(
            new.contains(r#""replay_gain":{"track_gain":-7.32}"#),
            "{new}"
        );
        let back: Track = serde_json::from_str(&new).unwrap();
        assert_eq!(back.replay_gain, t.replay_gain);
    }
}
