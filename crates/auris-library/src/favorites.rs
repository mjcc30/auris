//! Favorites (tracks, albums, artists) and pins (albums, playlists, radios).

use auris_core::{
    Album, Artist, AurisError, FavKind, Favorites, PinKind, Pins, Playlist, Result, Track,
};
use auris_store::View;

use crate::Library;
use crate::store::known;

/// The records of these ids, in their order. Unknown ids are left out.
pub(crate) fn resolved<T>(
    view: &dyn View,
    ids: &[String],
    find: impl Fn(&dyn View, &str) -> auris_store::Result<Option<T>>,
) -> auris_store::Result<Vec<T>> {
    let found = ids.iter().map(|id| known(find(view, id)));
    found.filter_map(|found| found.transpose()).collect()
}

impl Library {
    // ---------- favorites ----------

    /// Current favorites (list of IDs, insertion order).
    pub fn favorites(&self) -> Favorites {
        self.read(|v| v.favorites())
    }

    /// Makes every item a favorite, or none of them, in one write: all or
    /// nothing. No write when they already are.
    pub fn set_favorites(&self, items: &[(FavKind, &str)], on: bool) -> Result<()> {
        self.change(|c| {
            for (kind, id) in items {
                c.set_favorite(*kind, id, on)?;
            }
            Ok(())
        })
    }

    /// Toggles a favorite. Returns `true` if the resource is now a favorite.
    pub fn toggle_favorite(&self, kind: FavKind, id: &str) -> Result<bool> {
        let id = id.trim();
        if id.is_empty() {
            return Err(AurisError::other("id de favori vide"));
        }
        self.change(|c| {
            let added = c.set_favorite(kind, id, true)?;
            if !added {
                c.set_favorite(kind, id, false)?;
            }
            Ok(added)
        })
    }

    /// Resolved favorite tracks (unknown IDs are ignored).
    pub fn favorite_tracks(&self) -> Vec<Track> {
        self.read_list(|v| resolved(v, &v.favorites()?.tracks, |v, id| v.track(id)))
    }

    /// Resolved favorite albums.
    pub fn favorite_albums(&self) -> Vec<Album> {
        self.read_list(|v| resolved(v, &v.favorites()?.albums, |v, id| v.album(id)))
    }

    /// Resolved favorite artists.
    pub fn favorite_artists(&self) -> Vec<Artist> {
        self.read_list(|v| resolved(v, &v.favorites()?.artists, |v, id| v.artist(id)))
    }

    // ---------- pins (#70) ----------

    /// Current pins (lists of IDs, insertion order).
    pub fn pins(&self) -> Pins {
        self.read(|v| v.pins())
    }

    /// Toggles a pin. Returns `true` if the resource is now pinned.
    pub fn toggle_pin(&self, kind: PinKind, id: &str) -> Result<bool> {
        let id = id.trim();
        if id.is_empty() {
            return Err(AurisError::other("id vide".to_string()));
        }
        self.change(|c| {
            let added = c.set_pin(kind, id, true)?;
            if !added {
                c.set_pin(kind, id, false)?;
            }
            Ok(added)
        })
    }

    /// Resolved pinned albums (pin order, unknown IDs ignored).
    pub fn pinned_albums(&self) -> Vec<Album> {
        self.read_list(|v| resolved(v, &v.pins()?.albums, |v, id| v.album(id)))
    }

    /// Resolved pinned playlists (pin order).
    pub fn pinned_playlists(&self) -> Vec<Playlist> {
        self.read_list(|v| resolved(v, &v.pins()?.playlists, |v, id| v.playlist(id)))
    }
}
