//! Listening log: playback history and skips, both capped.

use auris_core::{HistoryEntry, Result, SkipEntry, Track};

use crate::{Library, TREE_HISTORY, TREE_SKIPS, dec, enc, se};

const HISTORY_KEY: &str = "all";
const SKIPS_KEY: &str = "all";
/// Recorded skips: max number of entries kept (#120).
const SKIPS_CAP: usize = 500;
/// Playback history: max number of entries kept (#69).
const HISTORY_CAP: usize = 500;

impl Library {
    // ---------- playback history (#69) ----------

    fn history_entries(&self) -> Vec<HistoryEntry> {
        self.tree(TREE_HISTORY)
            .get(HISTORY_KEY)
            .ok()
            .flatten()
            .and_then(|b| dec::<Vec<HistoryEntry>>(&b).ok())
            .unwrap_or_default()
    }

    /// Records the start of a play (consecutive dedup, capped at HISTORY_CAP).
    pub fn record_play(&self, track_id: &str) -> Result<()> {
        let mut h = self.history_entries();
        if h.last().map(|e| e.track_id.as_str()) == Some(track_id) {
            return Ok(()); // same track chained (clock tick): don't duplicate
        }
        h.push(HistoryEntry {
            track_id: track_id.to_string(),
            played_at: chrono::Utc::now().timestamp(),
        });
        if h.len() > HISTORY_CAP {
            h.drain(..h.len() - HISTORY_CAP);
        }
        self.tree(TREE_HISTORY)
            .insert(HISTORY_KEY, enc(&h)?)
            .map_err(se)?;
        Ok(())
    }

    /// Recent entries (most recent first), limited to `limit`.
    pub fn history(&self, limit: usize) -> Vec<HistoryEntry> {
        let mut h = self.history_entries();
        h.reverse();
        h.truncate(limit.max(1));
        h
    }

    /// History resolved into full tracks (unknown IDs are ignored).
    pub fn history_tracks(&self, limit: usize) -> Vec<(Track, i64)> {
        self.history(limit)
            .into_iter()
            .filter_map(|e| self.track(&e.track_id).map(|t| (t, e.played_at)))
            .collect()
    }

    /// Replaces the playback history (backup restore).
    pub fn restore_history(&self, h: &[HistoryEntry]) -> Result<()> {
        self.tree(TREE_HISTORY)
            .insert(HISTORY_KEY, enc(&h.to_vec())?)
            .map_err(se)?;
        Ok(())
    }

    // ---------- skips (#120 — Flow) ----------

    fn skip_entries(&self) -> Vec<SkipEntry> {
        self.tree(TREE_SKIPS)
            .get(SKIPS_KEY)
            .ok()
            .flatten()
            .and_then(|b| dec::<Vec<SkipEntry>>(&b).ok())
            .unwrap_or_default()
    }

    /// Records a manual skip on a track (Flow #120), capped at SKIPS_CAP.
    pub fn record_skip(&self, track_id: &str) -> Result<()> {
        let mut sk = self.skip_entries();
        sk.push(SkipEntry {
            track_id: track_id.to_string(),
            skipped_at: chrono::Utc::now().timestamp(),
        });
        if sk.len() > SKIPS_CAP {
            sk.drain(..sk.len() - SKIPS_CAP);
        }
        self.tree(TREE_SKIPS)
            .insert(SKIPS_KEY, enc(&sk)?)
            .map_err(se)?;
        Ok(())
    }

    /// Recent skips (most recent first), limited to `limit`.
    pub fn skips(&self, limit: usize) -> Vec<SkipEntry> {
        let mut sk = self.skip_entries();
        sk.reverse();
        sk.truncate(limit.max(1));
        sk
    }

    /// Skip counts per track (track_id -> number of skips).
    pub fn skip_counts(&self) -> std::collections::BTreeMap<String, u32> {
        let mut m = std::collections::BTreeMap::new();
        for e in self.skip_entries() {
            *m.entry(e.track_id).or_insert(0) += 1;
        }
        m
    }
}
