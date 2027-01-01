//! Listening log: playback history and skips, both capped.

use std::collections::{HashMap, HashSet};

use auris_core::{HistoryEntry, Result, SkipEntry, Track, fold};

use crate::Library;
use crate::store::known;

/// Recorded skips: max number of entries kept (#120).
pub(crate) const SKIPS_CAP: usize = 500;
/// Playback history: max number of entries kept (#69).
pub(crate) const HISTORY_CAP: usize = 500;

impl Library {
    // ---------- playback history (#69) ----------

    /// Records the start of a play (consecutive dedup, capped at HISTORY_CAP).
    pub fn record_play(&self, track_id: &str) -> Result<()> {
        self.record_plays(&[(track_id, None)])
    }

    /// `record_play` for several tracks, each with the Unix timestamp of its
    /// play, or `None` for now. A play sent late (an app that was offline,
    /// #1086) takes its place in the history; the same one twice counts once.
    pub fn record_plays(&self, plays: &[(&str, Option<i64>)]) -> Result<()> {
        self.change(|c| {
            let h = c.history()?;
            let mut latest = h.last().map(|e| (e.track_id.clone(), e.played_at));
            let mut seen: HashSet<(String, i64)> =
                h.into_iter().map(|e| (e.track_id, e.played_at)).collect();
            for (track_id, at) in plays {
                // same track chained (clock tick): don't duplicate
                if at.is_none() && latest.as_ref().is_some_and(|(id, _)| id == track_id) {
                    continue;
                }
                let track_id = track_id.to_string();
                let played_at = at.unwrap_or_else(|| chrono::Utc::now().timestamp());
                if !seen.insert((track_id.clone(), played_at)) && at.is_some() {
                    continue;
                }
                if latest.as_ref().is_none_or(|(_, last)| *last <= played_at) {
                    latest = Some((track_id.clone(), played_at));
                }
                let play = HistoryEntry {
                    track_id,
                    played_at,
                };
                c.add_play(&play, HISTORY_CAP)?;
            }
            Ok(())
        })
    }

    /// Recent entries (most recent first), limited to `limit`.
    pub fn history(&self, limit: usize) -> Vec<HistoryEntry> {
        last(self.read_list(|v| v.history()), limit)
    }

    /// History resolved into full tracks (unknown IDs are ignored).
    pub fn history_tracks(&self, limit: usize) -> Vec<(Track, i64)> {
        self.read_list(|v| {
            let mut tracks = Vec::new();
            for e in last(v.history()?, limit) {
                let track = known(v.track(&e.track_id))?;
                tracks.extend(track.map(|t| (t, e.played_at)));
            }
            Ok(tracks)
        })
    }

    /// Songs of an artist that were played or rated: the most played first, as
    /// counted in the history, then the best rated (#1086).
    pub fn top_tracks(&self, artist: &str, count: usize) -> Vec<Track> {
        let artist = fold(artist);
        let mut plays: HashMap<String, usize> = HashMap::new();
        for e in self.read_list(|v| v.history()) {
            *plays.entry(e.track_id).or_default() += 1;
        }
        let ratings = self.ratings();
        let tracks = self.shared_tracks();
        let mut top: Vec<(usize, u8, &Track)> = tracks
            .iter()
            .filter_map(|t| {
                let plays = plays.get(&t.id).copied().unwrap_or(0);
                let rating = ratings.get(&t.id).copied().unwrap_or(0);
                let known = plays > 0 || rating > 0;
                (known && (fold(&t.artist) == artist || fold(&t.album_artist) == artist))
                    .then_some((plays, rating, t))
            })
            .collect();
        top.sort_by(|a, b| (b.0, b.1, &a.2.title).cmp(&(a.0, a.1, &b.2.title)));
        top.into_iter()
            .take(count)
            .map(|(.., t)| t.clone())
            .collect()
    }

    // ---------- skips (#120 — Flow) ----------

    /// Records a manual skip on a track (Flow #120), capped at SKIPS_CAP. It waits
    /// for the disk: the next track must not wait for it.
    pub fn record_skip(&self, track_id: &str) -> Result<()> {
        let skip = SkipEntry {
            track_id: track_id.to_string(),
            skipped_at: chrono::Utc::now().timestamp(),
        };
        self.change(|c| Ok(c.add_skip(&skip, SKIPS_CAP)?))
    }

    /// Recent skips (most recent first), limited to `limit`.
    pub fn skips(&self, limit: usize) -> Vec<SkipEntry> {
        last(self.read_list(|v| v.skips()), limit)
    }

    /// Skip counts per track (track_id -> number of skips).
    pub fn skip_counts(&self) -> std::collections::BTreeMap<String, u32> {
        let mut m = std::collections::BTreeMap::new();
        for e in self.read_list(|v| v.skips()) {
            *m.entry(e.track_id).or_insert(0) += 1;
        }
        m
    }
}

/// The last `limit` entries, at least one, the most recent first.
fn last<T>(mut entries: Vec<T>, limit: usize) -> Vec<T> {
    entries.reverse();
    entries.truncate(limit.max(1));
    entries
}
