//! Favorites (tracks, albums, artists) and pins (albums, playlists, radios).

use auris_core::{
    Album, Artist, AurisError, FavKind, Favorites, MutexExt, PinKind, Pins, Playlist, Result, Track,
};

use crate::{Library, TREE_FAVS, TREE_PINS, dec, enc, se};

const FAVS_KEY: &str = "all";
const PINS_KEY: &str = "all";

fn list_of(f: &mut Favorites, kind: FavKind) -> &mut Vec<String> {
    match kind {
        FavKind::Track => &mut f.tracks,
        FavKind::Album => &mut f.albums,
        FavKind::Artist => &mut f.artists,
    }
}

impl Library {
    // ---------- favorites ----------

    /// Current favorites (list of IDs, insertion order).
    pub fn favorites(&self) -> Favorites {
        self.tree(TREE_FAVS)
            .get(FAVS_KEY)
            .ok()
            .flatten()
            .and_then(|b| dec::<Favorites>(&b).ok())
            .unwrap_or_default()
    }

    fn save_favorites(&self, f: &Favorites) -> Result<()> {
        self.tree(TREE_FAVS).insert(FAVS_KEY, enc(f)?).map_err(se)?;
        Ok(())
    }

    /// Replaces favorites (backup restore).
    pub fn restore_favorites(&self, f: &Favorites) -> Result<()> {
        let _keeping = self.covers.keeping.lock_or_recover();
        self.save_favorites(f)
    }

    /// Makes every item a favorite, or none of them, in one write: all or
    /// nothing. No write when they already are.
    pub fn set_favorites(&self, items: &[(FavKind, &str)], on: bool) -> Result<()> {
        let _keeping = self.covers.keeping.lock_or_recover();
        let mut f = self.favorites();
        let mut changed = false;
        for (kind, id) in items {
            let list = list_of(&mut f, *kind);
            if list.iter().any(|x| x == id) == on {
                continue;
            }
            changed = true;
            if on {
                list.push(id.to_string());
            } else {
                list.retain(|x| x != id);
            }
        }
        if changed {
            self.save_favorites(&f)?;
        }
        Ok(())
    }

    /// Toggles a favorite. Returns `true` if the resource is now a favorite.
    pub fn toggle_favorite(&self, kind: FavKind, id: &str) -> Result<bool> {
        let id = id.trim();
        if id.is_empty() {
            return Err(AurisError::other("id de favori vide"));
        }
        let _keeping = self.covers.keeping.lock_or_recover();
        let mut f = self.favorites();
        let list = list_of(&mut f, kind);
        let now = match list.iter().position(|x| x == id) {
            Some(pos) => {
                list.remove(pos);
                false
            }
            None => {
                list.push(id.to_string());
                true
            }
        };
        self.save_favorites(&f)?;
        Ok(now)
    }

    /// Resolved favorite tracks (unknown IDs are ignored).
    pub fn favorite_tracks(&self) -> Vec<Track> {
        self.favorites()
            .tracks
            .iter()
            .filter_map(|id| self.track(id))
            .collect()
    }

    /// Resolved favorite albums.
    pub fn favorite_albums(&self) -> Vec<Album> {
        self.favorites()
            .albums
            .iter()
            .filter_map(|id| self.album_entry(id))
            .collect()
    }

    /// Resolved favorite artists.
    pub fn favorite_artists(&self) -> Vec<Artist> {
        self.favorites()
            .artists
            .iter()
            .filter_map(|id| self.artist(id).map(|(a, _)| a))
            .collect()
    }

    // ---------- pins (#70) ----------

    /// Current pins (lists of IDs, insertion order).
    pub fn pins(&self) -> Pins {
        self.tree(TREE_PINS)
            .get(PINS_KEY)
            .ok()
            .flatten()
            .and_then(|b| dec::<Pins>(&b).ok())
            .unwrap_or_default()
    }

    fn save_pins(&self, p: &Pins) -> Result<()> {
        self.tree(TREE_PINS).insert(PINS_KEY, enc(p)?).map_err(se)?;
        Ok(())
    }

    /// Replaces pins (backup restore).
    pub fn restore_pins(&self, p: &Pins) -> Result<()> {
        let _keeping = self.covers.keeping.lock_or_recover();
        self.save_pins(p)
    }

    /// Toggles a pin. Returns `true` if the resource is now pinned.
    pub fn toggle_pin(&self, kind: PinKind, id: &str) -> Result<bool> {
        let id = id.trim();
        if id.is_empty() {
            return Err(AurisError::other("id vide".to_string()));
        }
        let _keeping = self.covers.keeping.lock_or_recover();
        let mut p = self.pins();
        let list = match kind {
            PinKind::Album => &mut p.albums,
            PinKind::Playlist => &mut p.playlists,
            PinKind::Radio => &mut p.radios,
        };
        let on = match list.iter().position(|x| x == id) {
            Some(i) => {
                list.remove(i);
                false
            }
            None => {
                list.push(id.to_string());
                true
            }
        };
        self.save_pins(&p)?;
        Ok(on)
    }

    /// Resolved pinned albums (pin order, unknown IDs ignored).
    pub fn pinned_albums(&self) -> Vec<Album> {
        self.pins()
            .albums
            .iter()
            .filter_map(|id| self.album_entry(id))
            .collect()
    }

    /// Resolved pinned playlists (pin order).
    pub fn pinned_playlists(&self) -> Vec<Playlist> {
        self.pins()
            .playlists
            .iter()
            .filter_map(|id| self.playlist(id).map(|(p, _)| p))
            .collect()
    }
}
