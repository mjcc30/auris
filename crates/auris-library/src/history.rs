//! Listening log: playback history and skips, both capped.

use std::collections::{HashMap, HashSet};

use auris_core::{HistoryEntry, MutexExt, Result, SkipEntry, Track, fold};

use crate::disk::waiting;
use crate::{Library, TREE_HISTORY, TREE_SKIPS, dec, enc, se};

const HISTORY_KEY: &str = "all";
const SKIPS_KEY: &str = "all";
/// Recorded skips: max number of entries kept (#120).
pub(crate) const SKIPS_CAP: usize = 500;
/// Playback history: max number of entries kept (#69).
pub(crate) const HISTORY_CAP: usize = 500;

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
        self.record_plays(&[(track_id, None)])
    }

    /// `record_play` for several tracks, each with the Unix timestamp of its
    /// play, or `None` for now. A play sent late (an app that was offline,
    /// #1086) takes its place in the history; the same one twice counts once.
    pub fn record_plays(&self, plays: &[(&str, Option<i64>)]) -> Result<()> {
        let _writing = waiting(|| self.covers.history_writing.lock_or_recover());
        let mut h = self.history_entries();
        let before = h.len();
        // sorted once at the end: a request can bring thousands of plays
        let mut latest = h.last().map(|e| (e.track_id.clone(), e.played_at));
        let mut seen: HashSet<(String, i64)> = h
            .iter()
            .map(|e| (e.track_id.clone(), e.played_at))
            .collect();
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
            h.push(HistoryEntry {
                track_id,
                played_at,
            });
        }
        if h.len() == before {
            return Ok(());
        }
        h.sort_by_key(|e| e.played_at);
        if h.len() > HISTORY_CAP {
            h.drain(..h.len() - HISTORY_CAP);
        }
        self.tree(TREE_HISTORY)
            .save([(HISTORY_KEY, Some(enc(&h)?))])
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

    /// Songs of an artist that were played or rated: the most played first, as
    /// counted in the history, then the best rated (#1086).
    pub fn top_tracks(&self, artist: &str, count: usize) -> Vec<Track> {
        let artist = fold(artist);
        let mut plays: HashMap<String, usize> = HashMap::new();
        for e in self.history_entries() {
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

    /// Replaces the playback history (backup restore) by one in the order of
    /// `history`: most recent first.
    pub fn restore_history(&self, h: &[HistoryEntry]) -> Result<()> {
        let _writing = waiting(|| self.covers.history_writing.lock_or_recover());
        let mut h = h.to_vec();
        h.reverse();
        h.sort_by_key(|e| e.played_at);
        self.tree(TREE_HISTORY)
            .save([(HISTORY_KEY, Some(enc(&h)?))])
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

    /// Records a manual skip on a track (Flow #120), capped at SKIPS_CAP. Not
    /// synced: nobody is told it is saved, and the next track waits for it.
    pub fn record_skip(&self, track_id: &str) -> Result<()> {
        let _writing = self.covers.skips_writing.lock_or_recover();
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
