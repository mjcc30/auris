//! Online services: their entries are named by title and addressed by id, and
//! their folders make one huge tree.

use auris_core::SourceKind;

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
}
