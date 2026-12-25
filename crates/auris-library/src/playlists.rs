//! Stored playlists, static and smart (the rules are evaluated in `smart`).

use auris_core::{AurisError, Playlist, Result, SmartRules, Track};

use crate::smart::eval_smart_tracks;
use crate::{Library, TREE_PLAYLISTS, dec, enc, se};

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
        let name = name.trim();
        if name.is_empty() {
            return Err(AurisError::other("nom de playlist vide"));
        }
        let p = Playlist {
            id: uuid::Uuid::new_v4().to_string(),
            name: name.to_string(),
            track_ids,
            created_at: chrono::Utc::now().timestamp(),
            changed_at: None,
            rules: None,
        };
        self.tree(TREE_PLAYLISTS)
            .insert(p.id.as_bytes(), enc(&p)?)
            .map_err(se)?;
        Ok(p)
    }

    /// Adds tracks to an existing playlist (duplicate IDs are
    /// ignored). Returns the updated playlist, or None if not found.
    pub fn add_to_playlist(&self, id: &str, track_ids: Vec<String>) -> Result<Option<Playlist>> {
        let raw = self.tree(TREE_PLAYLISTS).get(id.as_bytes()).ok().flatten();
        let mut p: Playlist = match raw.and_then(|v| dec::<Playlist>(&v).ok()) {
            Some(p) => p,
            None => return Ok(None),
        };
        for tid in track_ids {
            if !p.track_ids.contains(&tid) {
                p.track_ids.push(tid);
            }
        }
        p.changed_at = Some(chrono::Utc::now().timestamp());
        self.tree(TREE_PLAYLISTS)
            .insert(p.id.as_bytes(), enc(&p)?)
            .map_err(se)?;
        Ok(Some(p))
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
        Ok(self
            .tree(TREE_PLAYLISTS)
            .remove(id.as_bytes())
            .map_err(se)?
            .is_some())
    }

    /// Creates a smart playlist (#98): dynamic list evaluated on each read.
    pub fn create_smart_playlist(&self, name: &str, rules: SmartRules) -> Result<Playlist> {
        let mut p = self.create_playlist(name, Vec::new())?;
        p.rules = Some(rules);
        self.tree(TREE_PLAYLISTS)
            .insert(p.id.as_bytes(), enc(&p)?)
            .map_err(se)?;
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
        let raw = self.tree(TREE_PLAYLISTS).get(id.as_bytes()).ok().flatten();
        let mut p: Playlist = match raw.and_then(|v| dec(&v).ok()) {
            Some(p) => p,
            None => return Ok(None),
        };
        if let Some(n) = name {
            let n = n.trim();
            if n.is_empty() {
                return Err(AurisError::other("nom de playlist vide"));
            }
            p.name = n.to_string();
        }
        if let Some(r) = rules {
            p.rules = r;
        }
        if let Some(ids) = track_ids
            && p.rules.is_none()
        {
            p.track_ids = ids;
        }
        p.changed_at = Some(chrono::Utc::now().timestamp());
        self.tree(TREE_PLAYLISTS)
            .insert(p.id.as_bytes(), enc(&p)?)
            .map_err(se)?;
        Ok(Some(p))
    }

    /// Evaluates smart playlist rules (#98) against the library:
    /// filter (AND/OR), sort, limit.
    pub fn eval_smart(&self, rules: &SmartRules) -> Vec<Track> {
        eval_smart_tracks(self.tracks(), rules)
    }

    /// Adds/replaces playlists (backup restore).
    pub fn restore_playlists(&self, ps: &[Playlist]) -> Result<()> {
        for p in ps {
            self.tree(TREE_PLAYLISTS)
                .insert(p.id.as_bytes(), enc(p)?)
                .map_err(se)?;
        }
        Ok(())
    }
}
