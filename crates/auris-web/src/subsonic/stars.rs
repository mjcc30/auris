//! Favorites (#103, #840): `star`/`unstar`, `getStarred`/`getStarred2` and the
//! `starred` attribute of songs, albums and artists. Ratings (#1086):
//! `setRating` and `userRating`.

use std::collections::{BTreeMap, HashSet};

use auris_core::{AlbumList, FavKind, Favorites};
use auris_library::Library;
use serde_json::{Value, json};

use super::{
    handlers::Call,
    reply::{Reply, fail, missing, not_saved, ok},
    serialize::{AlbumShape, Entities},
    util::param,
};

pub(super) fn answer(call: &Call) -> Option<Reply> {
    let lib = &call.state.library;
    Some(match call.method {
        "star" => star(lib, call.pairs, true),
        "unstar" => star(lib, call.pairs, false),
        "getStarred" => starred(lib, "starred", Entities::album_folder),
        "getStarred2" => starred(lib, "starred2", Entities::album_entry),
        "setRating" => set_rating(lib, call),
        _ => return None,
    })
}

/// Value of `starred`. The API wants a date, the favorites store keeps none:
/// the Unix epoch stands for "starred, date unknown". Clients test the
/// presence of the attribute, and typed ones still parse a valid date.
const STARRED_DATE_UNKNOWN: &str = "1970-01-01T00:00:00Z";

/// Snapshot of the favorites and ratings, for the serializers.
pub(super) struct Stars {
    tracks: HashSet<String>,
    albums: HashSet<String>,
    artists: HashSet<String>,
    ratings: BTreeMap<String, u8>,
}

impl Stars {
    pub(super) fn load(lib: &Library) -> Self {
        let f = lib.favorites();
        Self {
            tracks: f.tracks.into_iter().collect(),
            albums: f.albums.into_iter().collect(),
            artists: f.artists.into_iter().collect(),
            ratings: lib.ratings(),
        }
    }

    /// Adds `starred` to a serialized entity when it is a favorite, and
    /// `userRating` when it is rated; both are absent otherwise.
    pub(super) fn mark(&self, kind: FavKind, id: &str, entity: &mut Value) {
        if let Some(rating) = self.ratings.get(id) {
            entity["userRating"] = json!(rating);
        }
        let set = match kind {
            FavKind::Track => &self.tracks,
            FavKind::Album => &self.albums,
            FavKind::Artist => &self.artists,
        };
        if set.contains(id) {
            entity["starred"] = json!(STARRED_DATE_UNKNOWN);
        }
    }
}

fn is_favorite(f: &Favorites, kind: FavKind, id: &str) -> bool {
    let list = match kind {
        FavKind::Track => &f.tracks,
        FavKind::Album => &f.albums,
        FavKind::Artist => &f.artists,
    };
    list.iter().any(|x| x == id)
}

fn in_library(lib: &Library, kind: FavKind, id: &str) -> bool {
    match kind {
        FavKind::Track => lib.track(id).is_some(),
        FavKind::Album => lib.album_entry(id).is_some(),
        FavKind::Artist => lib.artist(id).is_some(),
    }
}

/// `star`/`unstar`: sets/removes every `id` (track, otherwise album, otherwise
/// artist), `albumId` and `artistId` of the request. An unknown id fails the
/// whole request before anything is written.
fn star(lib: &Library, pairs: &[(String, String)], on: bool) -> Reply {
    let favorites = lib.favorites();
    let mut targets = Vec::new();
    for (key, id) in pairs.iter().filter(|(_, id)| !id.is_empty()) {
        let kinds: &[FavKind] = match key.as_str() {
            "id" => &[FavKind::Track, FavKind::Album, FavKind::Artist],
            "albumId" => &[FavKind::Album],
            "artistId" => &[FavKind::Artist],
            _ => continue,
        };
        // a favorite whose resource left the library can still be removed
        let Some(kind) = kinds
            .iter()
            .copied()
            .find(|k| in_library(lib, *k, id) || is_favorite(&favorites, *k, id))
        else {
            return fail(70, &format!("Not found: {id}"));
        };
        targets.push((kind, id));
    }
    if targets.is_empty() {
        return missing("id, albumId or artistId");
    }
    for (kind, id) in targets {
        // read again each time: a repeated id must not toggle back
        if is_favorite(&lib.favorites(), kind, id) != on
            && let Err(e) = lib.toggle_favorite(kind, id)
        {
            return not_saved(&e);
        }
    }
    ok(json!({}))
}

/// `setRating`: `rating` from 1 to 5, 0 removes it.
fn set_rating(lib: &Library, call: &Call) -> Reply {
    let Some(id) = param(call.params, "id") else {
        return missing("id");
    };
    let Some(rating) = param(call.params, "rating") else {
        return missing("rating");
    };
    let Some(rating) = rating.parse::<u8>().ok().filter(|r| *r <= 5) else {
        return fail(0, "rating must be 0 to 5");
    };
    let kinds = [FavKind::Track, FavKind::Album, FavKind::Artist];
    // the rating of what left the library can still be removed
    if !kinds.into_iter().any(|k| in_library(lib, k, id)) && !lib.ratings().contains_key(id) {
        return fail(70, &format!("Not found: {id}"));
    }
    match lib.set_rating(id, rating) {
        Ok(()) => ok(json!({})),
        Err(e) => not_saved(&e),
    }
}

/// `getStarred` (`key` = `starred`) and `getStarred2` (`starred2`): same data,
/// except the shape of the albums.
fn starred<'a>(lib: &'a Library, key: &str, shape: AlbumShape<'a>) -> Reply {
    let entities = Entities::load(lib);
    let songs: Vec<Value> = lib
        .favorite_tracks()
        .iter()
        .map(|t| entities.song(t))
        .collect();
    let albums: Vec<Value> = lib
        .album_list(AlbumList::Starred, 0, usize::MAX)
        .iter()
        .map(|a| shape(&entities, a))
        .collect();
    let artists: Vec<Value> = lib
        .favorite_artists()
        .iter()
        .map(|a| entities.artist(a, None))
        .collect();
    ok(json!({ key: { "artist": artists, "album": albums, "song": songs } }))
}
