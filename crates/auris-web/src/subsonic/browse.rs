//! Browsing and search: `getGenres`, `getArtists`, `getArtist`, `getAlbum`,
//! `getSong`, `search3`, `getSongsByGenre`, `getRandomSongs`.

use std::collections::HashMap;

use auris_library::Library;
use axum::response::Response;
use serde_json::{Value, json};

use super::{
    handlers::Call,
    reply::{fail, ok},
    serialize::Entities,
    util::{get_usize, param},
};

pub(super) fn answer(call: &Call) -> Option<Response> {
    let (lib, params) = (&call.state.library, call.params);
    Some(match call.method {
        "getGenres" => genres(lib),
        "getArtists" => artists(lib),
        "getArtist" => artist(lib, params),
        "getAlbum" => album(lib, params),
        "getSong" => song(lib, params),
        "search3" => search3(lib, params),
        "getSongsByGenre" => songs_by_genre(lib, params),
        "getRandomSongs" => random_songs(lib, params),
        _ => return None,
    })
}

fn genres(lib: &Library) -> Response {
    let genres: Vec<Value> = lib
        .genres()
        .iter()
        .map(
            |g| json!({ "value": g.name, "albumCount": g.album_count, "songCount": g.track_count }),
        )
        .collect();
    ok(json!({ "genres": { "genre": genres } }))
}

fn artists(lib: &Library) -> Response {
    let entities = Entities::load(lib);
    let artists = lib.artists();
    let mut by_index: HashMap<String, Vec<Value>> = HashMap::new();
    for a in &artists {
        let c = a
            .name
            .trim_start()
            .chars()
            .next()
            .map(|c| c.to_ascii_uppercase().to_string())
            .unwrap_or_else(|| "#".into());
        let key = if c
            .chars()
            .next()
            .map(|c| c.is_ascii_alphabetic())
            .unwrap_or(false)
        {
            c
        } else {
            "#".into()
        };
        by_index
            .entry(key)
            .or_default()
            .push(entities.artist(a, None));
    }
    let mut index: Vec<Value> = by_index
        .into_iter()
        .map(|(name, artist)| json!({ "name": name, "artist": artist }))
        .collect();
    index.sort_by(|a, b| a["name"].as_str().cmp(&b["name"].as_str()));
    ok(json!({ "artists": { "ignoredArticles": "", "index": index } }))
}

fn artist(lib: &Library, params: &HashMap<String, String>) -> Response {
    let Some(id) = param(params, "id") else {
        return fail(10, "paramètre id requis");
    };
    let Some((a, albums)) = lib.artist(id) else {
        return fail(70, "artiste introuvable");
    };
    let entities = Entities::load(lib);
    let albums: Vec<Value> = albums.iter().map(|a| entities.album(a, None)).collect();
    ok(json!({ "artist": entities.artist(&a, Some(albums)) }))
}

fn album(lib: &Library, params: &HashMap<String, String>) -> Response {
    let Some(id) = param(params, "id") else {
        return fail(10, "paramètre id requis");
    };
    let Some((a, tracks)) = lib.album(id) else {
        return fail(70, "album introuvable");
    };
    let entities = Entities::load(lib);
    let mut songs: Vec<Value> = tracks.iter().map(|t| entities.song(t)).collect();
    songs.sort_by_key(|c| {
        (
            c["discNumber"].as_u64().unwrap_or(1),
            c["track"].as_u64().unwrap_or(0),
        )
    });
    ok(json!({ "album": entities.album(&a, Some(songs)) }))
}

fn song(lib: &Library, params: &HashMap<String, String>) -> Response {
    let Some(id) = param(params, "id") else {
        return fail(10, "paramètre id requis");
    };
    let Some(t) = lib.track(id) else {
        return fail(70, "piste introuvable");
    };
    let entities = Entities::load(lib);
    ok(json!({ "song": entities.song(&t) }))
}

fn search3(lib: &Library, params: &HashMap<String, String>) -> Response {
    let entities = Entities::load(lib);
    let q = param(params, "query").unwrap_or("");
    let res = lib.search_grouped(q, None);
    let ac = get_usize(params, "artistCount", 20);
    let alc = get_usize(params, "albumCount", 20);
    let sc = get_usize(params, "songCount", 50);
    ok(json!({
        "searchResult3": {
            "artist": res.artists.items.into_iter().take(ac).map(|a| entities.artist(&a, None)).collect::<Vec<_>>(),
            "album": res.albums.items.into_iter().take(alc).map(|a| entities.album(&a, None)).collect::<Vec<_>>(),
            "song": res.tracks.items.into_iter().take(sc).map(|t| entities.song(&t)).collect::<Vec<_>>(),
        }
    }))
}

fn songs_by_genre(lib: &Library, params: &HashMap<String, String>) -> Response {
    let entities = Entities::load(lib);
    let genre = param(params, "genre").unwrap_or("");
    let offset = get_usize(params, "offset", 0);
    let count = get_usize(params, "count", 50);
    let tracks = lib.tracks_filtered(Some(genre), None);
    let songs: Vec<Value> = tracks
        .into_iter()
        .skip(offset)
        .take(count)
        .map(|t| entities.song(&t))
        .collect();
    ok(json!({ "songsByGenre": { "song": songs } }))
}

fn random_songs(lib: &Library, params: &HashMap<String, String>) -> Response {
    let entities = Entities::load(lib);
    let size = get_usize(params, "size", 50);
    let genre = param(params, "genre");
    let mut tracks = lib.tracks_filtered(genre, None);
    // pseudo-random draw (seed = time) enough for a client
    let seed = chrono::Utc::now().timestamp() as u64;
    tracks.sort_by_key(|t| {
        let mut h = seed;
        for b in t.id.bytes() {
            h = h.wrapping_mul(31).wrapping_add(b as u64);
        }
        h
    });
    let songs: Vec<Value> = tracks
        .into_iter()
        .take(size)
        .map(|t| entities.song(&t))
        .collect();
    ok(json!({ "randomSongs": { "song": songs } }))
}
