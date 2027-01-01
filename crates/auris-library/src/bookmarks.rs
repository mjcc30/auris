//! Bookmarks of the Subsonic apps (#1086): one per track, for the server, which
//! has one user.

use auris_core::{Bookmark, Result};

use crate::Library;

impl Library {
    /// Oldest first.
    pub fn bookmarks(&self) -> Vec<Bookmark> {
        let mut all = self.read(|v| v.bookmarks());
        all.sort_by(|a, b| (a.created_at, &a.track_id).cmp(&(b.created_at, &b.track_id)));
        all
    }

    /// Sets the bookmark of a track; `created_at` stays that of the first one.
    pub fn set_bookmark(&self, track_id: &str, position_ms: u64, comment: &str) -> Result<()> {
        self.change(|c| {
            let now = chrono::Utc::now().timestamp();
            let old = c.bookmarks()?.into_iter().find(|b| b.track_id == track_id);
            let bookmark = Bookmark {
                track_id: track_id.to_string(),
                position_ms,
                comment: comment.to_string(),
                created_at: old.map_or(now, |b| b.created_at),
                changed_at: now,
            };
            Ok(c.put_bookmark(&bookmark)?)
        })
    }

    /// Nothing to remove is not an error, and writes nothing.
    pub fn delete_bookmark(&self, track_id: &str) -> Result<()> {
        self.change(|c| Ok(c.remove_bookmark(track_id)?))
    }
}
