//! Online services: their entries are named by title and addressed by id, and
//! their folders make one huge tree.

use std::time::Instant;

use auris_core::{BrowseEntry, MutexExt, SourceKind};

use super::SourcesManager;

pub(super) fn is_catalogue(kind: &SourceKind) -> bool {
    matches!(
        kind,
        SourceKind::Deezer
            | SourceKind::SpotifyProbe
            | SourceKind::Jamendo { .. }
            | SourceKind::Qobuz { .. }
            | SourceKind::Tidal { .. }
            | SourceKind::Youtube { .. }
    )
}

impl SourcesManager {
    /// Whether `uri` is in an online service (#1134).
    pub fn in_catalogue(&self, uri: &str) -> bool {
        self.kind_of(uri).is_some_and(|k| is_catalogue(&k))
    }

    /// Kind of the source of a `src://` address.
    pub fn kind_of(&self, uri: &str) -> Option<SourceKind> {
        let (id, _) = crate::parse_src_uri(uri)?;
        self.get(&id).map(|s| s.kind)
    }

    /// The track a list or the last search showed at `uri`, with what it said
    /// about it: asking for that track alone costs no request (#1138).
    pub(super) fn listed(&self, uri: &str) -> Option<BrowseEntry> {
        let cache = self.browse_cache.lock_or_recover();
        cache
            .values()
            .filter_map(|(at, entries)| {
                let found = entries.iter().find(|e| !e.is_dir && e.uri == uri)?;
                Some((at, found))
            })
            .max_by_key(|(at, _)| *at)
            .map(|(_, e)| e.clone())
    }

    /// Keeps what a search of source `id` found with its listings, for
    /// [`Self::listed`].
    pub(super) fn remember_found(&self, id: &str, found: &[BrowseEntry]) {
        let kept = (Instant::now(), found.to_vec());
        let key = format!("src://{id}?search");
        self.browse_cache.lock_or_recover().insert(key, kept);
    }
}
