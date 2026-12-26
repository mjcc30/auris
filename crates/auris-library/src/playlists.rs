//! Stored playlists, static and smart (the rules are evaluated in `smart`).

use std::collections::HashSet;
use std::ops::Range;

use auris_core::{AurisError, MutexExt, Playlist, Result, SmartRules, Track};

use crate::smart::eval_smart_tracks;
use crate::{Library, TREE_PLAYLISTS, TREE_TRACKS, dec, enc, se};

fn valid_name(name: &str) -> Result<String> {
    match name.trim() {
        "" => Err(AurisError::other("nom de playlist vide")),
        name => Ok(name.to_string()),
    }
}

impl Library {
    // ---------- playlists ----------

    pub fn playlists(&self) -> Vec<Playlist> {
        let tree = self.tree(TREE_PLAYLISTS);
        let mut out: Vec<Playlist> = tree
            .iter()
            .filter_map(|r| r.ok())
            .filter_map(|(_, v)| dec::<Playlist>(&v).ok())
            .collect();
        out.sort_by_key(|a| std::cmp::Reverse(a.created_at));
        out
    }

    /// Creates a playlist. Unknown IDs are filtered out on read.
    pub fn create_playlist(&self, name: &str, track_ids: Vec<String>) -> Result<Playlist> {
        let _keeping = self.covers.keeping.lock_or_recover();
        self.new_playlist(name, track_ids, None)
    }

    /// `create_playlist`, or `None` when a playlist already has this name.
    pub fn create_playlist_if_new(
        &self,
        name: &str,
        track_ids: Vec<String>,
    ) -> Result<Option<Playlist>> {
        let _keeping = self.covers.keeping.lock_or_recover();
        if self.playlists().iter().any(|p| p.name == name.trim()) {
            return Ok(None);
        }
        self.new_playlist(name, track_ids, None).map(Some)
    }

    /// Call it with `keeping` held.
    fn new_playlist(
        &self,
        name: &str,
        track_ids: Vec<String>,
        rules: Option<SmartRules>,
    ) -> Result<Playlist> {
        let p = Playlist {
            id: uuid::Uuid::new_v4().to_string(),
            name: valid_name(name)?,
            track_ids,
            created_at: chrono::Utc::now().timestamp(),
            changed_at: None,
            rules,
        };
        self.store_playlist(&p)?;
        Ok(p)
    }

    /// Writes a playlist and tells who waits for it. Call it with `keeping` held.
    fn store_playlist(&self, p: &Playlist) -> Result<()> {
        self.tree(TREE_PLAYLISTS)
            .insert(p.id.as_bytes(), enc(p)?)
            .map_err(se)?;
        self.changes.playlists();
        Ok(())
    }

    /// Renames a playlist if `name` is given, and changes it from what it is
    /// now: `edit` sees the changes of every other request. Nothing is written
    /// if it refuses. Returns the updated playlist, or None if not found.
    pub fn edit_playlist<E: From<AurisError>>(
        &self,
        id: &str,
        name: Option<&str>,
        edit: impl FnOnce(&mut Playlist) -> std::result::Result<(), E>,
    ) -> std::result::Result<Option<Playlist>, E> {
        let _keeping = self.covers.keeping.lock_or_recover();
        let raw = self.tree(TREE_PLAYLISTS).get(id.as_bytes()).ok().flatten();
        let Some(mut p) = raw.and_then(|v| dec::<Playlist>(&v).ok()) else {
            return Ok(None);
        };
        if let Some(name) = name {
            p.name = valid_name(name)?;
        }
        edit(&mut p)?;
        p.changed_at = Some(chrono::Utc::now().timestamp());
        self.store_playlist(&p)?;
        Ok(Some(p))
    }

    /// Adds tracks to an existing playlist (duplicate IDs are
    /// ignored). Returns the updated playlist, or None if not found.
    pub fn add_to_playlist(&self, id: &str, track_ids: Vec<String>) -> Result<Option<Playlist>> {
        self.edit_playlist(id, None, |p| {
            for tid in track_ids {
                if !p.track_ids.contains(&tid) {
                    p.track_ids.push(tid);
                }
            }
            Ok(())
        })
    }

    pub fn has_track(&self, id: &str) -> bool {
        let known = self.tree(TREE_TRACKS).contains_key(id.as_bytes());
        known.unwrap_or(false)
    }

    /// Where the songs that `playlist()` shows are in `track_ids`. A track that
    /// left the library is not shown: it has no place for a client, and stays.
    fn places(&self, p: &Playlist) -> Vec<usize> {
        let ids = p.track_ids.iter().enumerate();
        ids.filter(|(_, id)| self.has_track(id))
            .map(|(i, _)| i)
            .collect()
    }

    /// Number of songs of a static playlist, for an edit by places.
    pub fn song_count(&self, p: &Playlist) -> usize {
        self.places(p).len()
    }

    /// Puts tracks before the song at place `at`, or at the end.
    pub fn insert_songs(&self, p: &mut Playlist, at: usize, track_ids: Vec<String>) {
        let end = p.track_ids.len();
        let at = self.places(p).get(at).copied().unwrap_or(end);
        p.track_ids.splice(at..at, track_ids);
    }

    /// Takes the songs at the places `range` out of a playlist.
    pub fn take_songs(&self, p: &mut Playlist, range: Range<usize>) -> Vec<String> {
        let places = self.places(p).into_iter();
        let wanted: HashSet<usize> = places.take(range.end).skip(range.start).collect();
        let (mut taken, mut kept) = (Vec::new(), Vec::new());
        for (i, id) in std::mem::take(&mut p.track_ids).into_iter().enumerate() {
            match wanted.contains(&i) {
                true => taken.push(id),
                false => kept.push(id),
            }
        }
        p.track_ids = kept;
        taken
    }

    /// Playlist + its resolved tracks. For a smart playlist (#98), the tracks
    /// are evaluated dynamically from the rules; otherwise static IDs.
    pub fn playlist(&self, id: &str) -> Option<(Playlist, Vec<Track>)> {
        let p: Playlist = dec(&self.tree(TREE_PLAYLISTS).get(id.as_bytes()).ok()??).ok()?;
        let tracks = match &p.rules {
            Some(r) => self.eval_smart(r),
            None => p
                .track_ids
                .iter()
                .filter_map(|tid| self.track(tid))
                .collect(),
        };
        Some((p, tracks))
    }

    pub fn delete_playlist(&self, id: &str) -> Result<bool> {
        // `edit_playlist` must not write it again
        let _keeping = self.covers.keeping.lock_or_recover();
        let found = self
            .tree(TREE_PLAYLISTS)
            .remove(id.as_bytes())
            .map_err(se)?
            .is_some();
        if found {
            self.changes.playlists();
        }
        Ok(found)
    }

    /// Creates a smart playlist (#98): dynamic list evaluated on each read.
    pub fn create_smart_playlist(&self, name: &str, rules: SmartRules) -> Result<Playlist> {
        let _keeping = self.covers.keeping.lock_or_recover();
        self.new_playlist(name, Vec::new(), Some(rules))
    }

    /// Updates the name and/or rules of a playlist. `rules`: `Some(Some(r))`
    /// = smart playlist, `Some(None)` = back to static, `None` = unchanged.
    pub fn update_playlist(
        &self,
        id: &str,
        name: Option<&str>,
        rules: Option<Option<SmartRules>>,
        // Reordering (#106): replaces `track_ids` (same tracks, new
        // order). Ignored for a smart playlist (the order comes from the rules).
        track_ids: Option<Vec<String>>,
    ) -> Result<Option<Playlist>> {
        self.edit_playlist(id, name, |p| {
            if let Some(r) = rules {
                p.rules = r;
            }
            if let Some(ids) = track_ids
                && p.rules.is_none()
            {
                p.track_ids = ids;
            }
            Ok(())
        })
    }

    /// Evaluates smart playlist rules (#98) against the library:
    /// filter (AND/OR), sort, limit.
    pub fn eval_smart(&self, rules: &SmartRules) -> Vec<Track> {
        eval_smart_tracks(self.tracks(), rules)
    }

    /// Adds/replaces playlists (backup restore).
    pub fn restore_playlists(&self, ps: &[Playlist]) -> Result<()> {
        let _keeping = self.covers.keeping.lock_or_recover();
        for p in ps {
            self.store_playlist(p)?;
        }
        Ok(())
    }
}
