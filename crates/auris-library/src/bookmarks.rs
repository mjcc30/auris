//! Bookmarks of the Subsonic apps (#1086): one per track, for the server, which
//! has one user.

use std::collections::BTreeMap;

use auris_core::{Bookmark, Result};

use crate::{Library, TREE_BOOKMARKS, dec, enc, se};

impl Library {
    /// Oldest first.
    pub fn bookmarks(&self) -> Vec<Bookmark> {
        let tree = self.tree(TREE_BOOKMARKS);
        let mut all: Vec<Bookmark> = tree
            .iter()
            .flatten()
            .filter_map(|(_, v)| dec(&v).ok())
            .collect();
        all.sort_by(|a, b| (a.created_at, &a.track_id).cmp(&(b.created_at, &b.track_id)));
        all
    }

    /// Sets the bookmark of a track; `created_at` stays that of the first one.
    pub fn set_bookmark(&self, track_id: &str, position_ms: u64, comment: &str) -> Result<()> {
        let _keeping = self.keeping();
        let tree = self.tree(TREE_BOOKMARKS);
        let now = chrono::Utc::now().timestamp();
        let old = tree.get(track_id).map_err(se)?;
        let old = old.and_then(|v| dec::<Bookmark>(&v).ok());
        let bookmark = Bookmark {
            track_id: track_id.to_string(),
            position_ms,
            comment: comment.to_string(),
            created_at: old.map_or(now, |b| b.created_at),
            changed_at: now,
        };
        tree.save([(track_id, Some(enc(&bookmark)?))])
    }

    /// Nothing to remove is not an error, and writes nothing.
    pub fn delete_bookmark(&self, track_id: &str) -> Result<()> {
        let _keeping = self.keeping();
        let tree = self.tree(TREE_BOOKMARKS);
        if !tree.contains_key(track_id).map_err(se)? {
            return Ok(());
        }
        tree.save([(track_id, None)])
    }

    /// Replaces the bookmarks (backup restore).
    pub fn restore_bookmarks(&self, bookmarks: &[Bookmark]) -> Result<()> {
        let _keeping = self.keeping();
        let mut records: BTreeMap<_, _> = self
            .bookmarks()
            .into_iter()
            .map(|old| (old.track_id, None))
            .collect();
        for b in bookmarks {
            records.insert(b.track_id.clone(), Some(enc(b)?));
        }
        self.tree(TREE_BOOKMARKS).save(records)
    }
}
