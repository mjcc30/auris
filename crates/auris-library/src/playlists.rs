//! Stored playlists, static and smart (the rules are evaluated in `smart`).

use std::collections::HashSet;
use std::ops::Range;

use auris_core::{AurisError, Playlist, Result, SmartRules, Track};
use auris_store::{Change, View};

use crate::Library;
use crate::favorites::resolved;
use crate::smart::eval_smart_tracks;
use crate::store::known;

fn valid_name(name: &str) -> Result<String> {
    match name.trim() {
        "" => Err(AurisError::other("nom de playlist vide")),
        name => Ok(name.to_string()),
    }
}

fn newest_first(mut all: Vec<Playlist>) -> Vec<Playlist> {
    all.sort_by_key(|p| std::cmp::Reverse(p.created_at));
    all
}

/// Writes a new playlist.
fn create(
    c: &mut dyn Change,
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
    c.put_playlist(&p)?;
    Ok(p)
}

/// The library as an edit of a playlist sees it (see `Library::edit_playlist`).
///
/// An edit by places counts the songs that `playlist()` shows. A track that left
/// the library is not shown: it has no place for a client, and stays.
pub struct Songs<'a>(&'a dyn View);

impl Songs<'_> {
    pub fn playlists(&self) -> Result<Vec<Playlist>> {
        Ok(newest_first(self.0.playlists()?))
    }

    pub fn has(&self, id: &str) -> Result<bool> {
        Ok(known(self.0.track(id))?.is_some())
    }

    /// Where the songs shown are in `track_ids`.
    fn places(&self, p: &Playlist) -> Result<Vec<usize>> {
        let mut places = Vec::new();
        for (i, id) in p.track_ids.iter().enumerate() {
            if self.has(id)? {
                places.push(i);
            }
        }
        Ok(places)
    }

    /// Number of songs of a static playlist.
    pub fn count(&self, p: &Playlist) -> Result<usize> {
        Ok(self.places(p)?.len())
    }

    /// Puts tracks before the song at place `at`, or at the end.
    pub fn insert(&self, p: &mut Playlist, at: usize, track_ids: Vec<String>) -> Result<()> {
        let end = p.track_ids.len();
        let at = self.places(p)?.get(at).copied().unwrap_or(end);
        p.track_ids.splice(at..at, track_ids);
        Ok(())
    }

    /// Takes the songs at the places `range` out of a playlist.
    pub fn take(&self, p: &mut Playlist, range: Range<usize>) -> Result<Vec<String>> {
        let places = self.places(p)?.into_iter();
        let wanted: HashSet<usize> = places.take(range.end).skip(range.start).collect();
        let (mut taken, mut kept) = (Vec::new(), Vec::new());
        for (i, id) in std::mem::take(&mut p.track_ids).into_iter().enumerate() {
            match wanted.contains(&i) {
                true => taken.push(id),
                false => kept.push(id),
            }
        }
        p.track_ids = kept;
        Ok(taken)
    }
}

impl Library {
    // ---------- playlists ----------

    pub fn playlists(&self) -> Vec<Playlist> {
        newest_first(self.read_list(|v| v.playlists()))
    }

    /// Creates a playlist. Unknown IDs are filtered out on read.
    pub fn create_playlist(&self, name: &str, track_ids: Vec<String>) -> Result<Playlist> {
        let p = self.change(|c| create(c, name, track_ids, None))?;
        self.changes.playlists();
        Ok(p)
    }

    /// `create_playlist`, or `None` when a playlist already has this name.
    pub fn create_playlist_if_new(
        &self,
        name: &str,
        track_ids: Vec<String>,
    ) -> Result<Option<Playlist>> {
        let made = self.change(|c| {
            if c.playlists()?.iter().any(|p| p.name == name.trim()) {
                return Ok(None);
            }
            create(c, name, track_ids, None).map(Some)
        })?;
        if made.is_some() {
            self.changes.playlists();
        }
        Ok(made)
    }

    /// Renames a playlist if `name` is given, and changes it from what it is
    /// now: `edit` sees the changes of every other request. Nothing is written
    /// if it refuses. Returns the updated playlist, or None if not found.
    ///
    /// `edit` asks `Songs` about the library: no other change can come meanwhile,
    /// and the library itself would refuse to answer.
    pub fn edit_playlist<E: From<AurisError>>(
        &self,
        id: &str,
        name: Option<&str>,
        edit: impl FnOnce(&mut Playlist, &Songs) -> std::result::Result<(), E>,
    ) -> std::result::Result<Option<Playlist>, E> {
        let edited = self.covers.change(|c| {
            let found = known(c.playlist(id)).map_err(AurisError::from)?;
            let Some(mut p) = found else {
                return Ok(None);
            };
            if let Some(name) = name {
                p.name = valid_name(name)?;
            }
            edit(&mut p, &Songs(c))?;
            p.changed_at = Some(chrono::Utc::now().timestamp());
            c.put_playlist(&p).map_err(AurisError::from)?;
            Ok::<_, E>(Some(p))
        })?;
        if edited.is_some() {
            self.changes.playlists();
        }
        Ok(edited)
    }

    /// Adds tracks to an existing playlist (duplicate IDs are
    /// ignored). Returns the updated playlist, or None if not found.
    pub fn add_to_playlist(&self, id: &str, track_ids: Vec<String>) -> Result<Option<Playlist>> {
        self.edit_playlist(id, None, |p, _| {
            for tid in track_ids {
                if !p.track_ids.contains(&tid) {
                    p.track_ids.push(tid);
                }
            }
            Ok(())
        })
    }

    /// Playlist + its resolved tracks. For a smart playlist (#98), the tracks
    /// are evaluated dynamically from the rules; otherwise static IDs.
    pub fn playlist(&self, id: &str) -> Option<(Playlist, Vec<Track>)> {
        let (p, tracks) = self.read_list(|v| {
            let Some(p) = known(v.playlist(id))? else {
                return Ok(None);
            };
            let tracks = match p.rules {
                Some(_) => Vec::new(),
                None => resolved(v, &p.track_ids, |v, id| v.track(id))?,
            };
            Ok(Some((p, tracks)))
        })?;
        let tracks = match &p.rules {
            Some(rules) => self.eval_smart(rules),
            None => tracks,
        };
        Some((p, tracks))
    }

    pub fn delete_playlist(&self, id: &str) -> Result<bool> {
        let deleted = self.change(|c| Ok(c.remove_playlist(id)?))?;
        if deleted {
            self.changes.playlists();
        }
        Ok(deleted)
    }

    /// Creates a smart playlist (#98): dynamic list evaluated on each read.
    pub fn create_smart_playlist(&self, name: &str, rules: SmartRules) -> Result<Playlist> {
        let p = self.change(|c| create(c, name, Vec::new(), Some(rules)))?;
        self.changes.playlists();
        Ok(p)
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
        self.edit_playlist(id, name, |p, _| {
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
}
