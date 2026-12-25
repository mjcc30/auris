//! Playlists (#79, #840): `getPlaylists`, `getPlaylist`, `createPlaylist`,
//! `updatePlaylist`, `deletePlaylist`, on the same library functions as the
//! REST API. An invalid request is refused before anything is written.
//!
//! `comment` and `public` are accepted and ignored: Auris playlists have
//! neither, and clients send them along with a rename.

use std::collections::{HashMap, HashSet};

use auris_library::Library;
use serde_json::{Value, json};

use super::{
    handlers::Call,
    reply::{Reply, fail, missing, not_saved, ok},
    serialize::{Entities, playlist_json},
    util::{param, param_all},
};

pub(super) fn answer(call: &Call) -> Option<Reply> {
    let (lib, params) = (&call.state.library, call.params);
    Some(match call.method {
        "getPlaylists" => list(lib),
        "getPlaylist" => get(lib, params),
        "createPlaylist" => create(lib, params, call.pairs),
        "updatePlaylist" => update(lib, params, call.pairs),
        "deletePlaylist" => delete(lib, params),
        _ => return None,
    })
}

fn not_found() -> Reply {
    fail(70, "Playlist not found")
}

/// The content of a smart playlist (#98) comes from its rules.
fn smart_read_only() -> Reply {
    fail(50, "The content of a smart playlist comes from its rules")
}

/// Values of a repeated song parameter; the error names the first unknown id.
fn known_songs(
    lib: &Library,
    pairs: &[(String, String)],
    key: &str,
) -> Result<Vec<String>, String> {
    param_all(pairs, key)
        .map(|id| match lib.track(id) {
            Some(_) => Ok(id.to_string()),
            None => Err(format!("Song not found: {id}")),
        })
        .collect()
}

fn list(lib: &Library) -> Reply {
    let playlists: Vec<Value> = lib
        .playlists()
        .iter()
        .filter_map(|p| lib.playlist(&p.id))
        .map(|(p, tracks)| playlist_json(&p, &tracks))
        .collect();
    ok(json!({ "playlists": { "playlist": playlists } }))
}

fn with_entries(lib: &Library, id: &str) -> Reply {
    let Some((p, tracks)) = lib.playlist(id) else {
        return not_found();
    };
    let entities = Entities::load(lib);
    let mut v = playlist_json(&p, &tracks);
    v["entry"] = tracks.iter().map(|t| entities.song(t)).collect();
    ok(json!({ "playlist": v }))
}

fn get(lib: &Library, params: &HashMap<String, String>) -> Reply {
    match param(params, "id") {
        Some(id) => with_entries(lib, id),
        None => missing("id"),
    }
}

/// `createPlaylist`: a new playlist from `name`, or, with `playlistId`, the
/// whole content replaced by the `songId` list (and renamed if `name` is set).
fn create(lib: &Library, params: &HashMap<String, String>, pairs: &[(String, String)]) -> Reply {
    let name = param(params, "name").filter(|n| !n.trim().is_empty());
    let id = param(params, "playlistId");
    if id.is_none() && name.is_none() {
        return missing("name or playlistId");
    }
    if let Some(id) = id {
        match lib.playlist(id) {
            None => return not_found(),
            Some((p, _)) if p.rules.is_some() => return smart_read_only(),
            Some(_) => {}
        }
    }
    let songs = match known_songs(lib, pairs, "songId") {
        Ok(songs) => songs,
        Err(unknown) => return fail(70, &unknown),
    };
    let written = match id {
        Some(id) => lib.update_playlist(id, name, None, Some(songs)),
        None => lib
            .create_playlist(name.unwrap_or_default(), songs)
            .map(Some),
    };
    match written {
        Ok(Some(p)) => with_entries(lib, &p.id),
        Ok(None) => not_found(),
        Err(e) => not_saved(&e),
    }
}

/// `updatePlaylist`: `name`, repeated `songIdToAdd` (appended) and repeated
/// `songIndexToRemove`, whose indexes refer to the list before the change.
fn update(lib: &Library, params: &HashMap<String, String>, pairs: &[(String, String)]) -> Reply {
    let Some(id) = param(params, "playlistId") else {
        return missing("playlistId");
    };
    let Some((p, tracks)) = lib.playlist(id) else {
        return not_found();
    };
    let added = match known_songs(lib, pairs, "songIdToAdd") {
        Ok(songs) => songs,
        Err(unknown) => return fail(70, &unknown),
    };
    let mut removed = HashSet::new();
    for raw in param_all(pairs, "songIndexToRemove") {
        let Ok(index) = raw.parse::<usize>() else {
            return fail(0, &format!("Invalid songIndexToRemove: {raw}"));
        };
        if index >= tracks.len() {
            return fail(70, &format!("No song at index {index}"));
        }
        removed.insert(index);
    }
    let content = if added.is_empty() && removed.is_empty() {
        None
    } else if p.rules.is_some() {
        return smart_read_only();
    } else {
        // clients only see the tracks still in the library: the others have
        // no index, and stay
        let mut index = 0;
        let mut ids = p.track_ids;
        ids.retain(|tid| {
            if lib.track(tid).is_none() {
                return true;
            }
            index += 1;
            !removed.contains(&(index - 1))
        });
        ids.extend(added);
        Some(ids)
    };
    match lib.update_playlist(id, param(params, "name"), None, content) {
        Ok(Some(_)) => ok(json!({})),
        Ok(None) => not_found(),
        Err(e) => not_saved(&e),
    }
}

fn delete(lib: &Library, params: &HashMap<String, String>) -> Reply {
    let Some(id) = param(params, "id") else {
        return missing("id");
    };
    match lib.delete_playlist(id) {
        Ok(true) => ok(json!({})),
        Ok(false) => not_found(),
        Err(e) => not_saved(&e),
    }
}
