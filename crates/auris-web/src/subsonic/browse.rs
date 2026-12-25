//! Browsing and search: `getGenres`, `getArtists`, `getArtist`, `getAlbum`,
//! `getSong`, `getIndexes`, `getMusicDirectory`, `search2`, `search3`,
//! `getSongsByGenre`, `getRandomSongs`.

use std::collections::HashMap;

use auris_core::Track;
use auris_library::Library;
use serde_json::{Value, json};

use super::{
    handlers::Call,
    reply::{Reply, fail, missing, ok},
    serialize::{AlbumShape, Entities},
    util::{get_offset, get_usize, param, year},
};

pub(super) fn answer(call: &Call) -> Option<Reply> {
    let (lib, params) = (&call.state.library, call.params);
    Some(match call.method {
        "getGenres" => genres(lib),
        "getArtists" => artists(lib),
        "getArtist" => artist(lib, params),
        "getAlbum" => album(lib, params),
        "getSong" => song(lib, params),
        "getIndexes" => indexes(lib),
        "getMusicDirectory" => directory(lib, params),
        "search2" => search(lib, params, "searchResult2", Entities::album_folder),
        "search3" => search(lib, params, "searchResult3", Entities::album_entry),
        "getSongsByGenre" => songs_by_genre(lib, params),
        "getRandomSongs" => random_songs(lib, params),
        _ => return None,
    })
}

fn genres(lib: &Library) -> Reply {
    let genres: Vec<Value> = lib
        .genres()
        .iter()
        .map(
            |g| json!({ "value": g.name, "albumCount": g.album_count, "songCount": g.track_count }),
        )
        .collect();
    ok(json!({ "genres": { "genre": genres } }))
}

fn artists(lib: &Library) -> Reply {
    ok(json!({ "artists": { "ignoredArticles": "", "index": index(lib) } }))
}

/// `getArtists` for the apps that browse folders: here an artist is a folder of
/// albums, an album a folder of songs. `ifModifiedSince` is ignored: nothing
/// dates a new tag or a removed file, the app would miss them.
fn indexes(lib: &Library) -> Reply {
    ok(json!({ "indexes": {
        "ignoredArticles": "",
        "lastModified": lib.last_added_at().unwrap_or(0) * 1_000,
        "index": index(lib),
    } }))
}

/// Artists by first letter.
fn index(lib: &Library) -> Vec<Value> {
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
    index
}

fn artist(lib: &Library, params: &HashMap<String, String>) -> Reply {
    let Some(id) = param(params, "id") else {
        return missing("id");
    };
    let Some((a, albums)) = lib.artist(id) else {
        return fail(70, "Artist not found");
    };
    let entities = Entities::load(lib);
    let albums: Vec<Value> = albums.iter().map(|a| entities.album_entry(a)).collect();
    ok(json!({ "artist": entities.artist(&a, Some(albums)) }))
}

fn album(lib: &Library, params: &HashMap<String, String>) -> Reply {
    let Some(id) = param(params, "id") else {
        return missing("id");
    };
    let Some((a, tracks)) = lib.album(id) else {
        return fail(70, "Album not found");
    };
    let entities = Entities::load(lib);
    let songs = album_songs(&entities, tracks);
    ok(json!({ "album": entities.album(&a, Some(songs)) }))
}

fn album_songs(entities: &Entities, mut tracks: Vec<Track>) -> Vec<Value> {
    tracks.sort_by_key(|t| (t.disc_number.unwrap_or(1), t.track_number.unwrap_or(0)));
    tracks.iter().map(|t| entities.song(t)).collect()
}

/// `getMusicDirectory`: the albums of an artist or the songs of an album.
fn directory(lib: &Library, params: &HashMap<String, String>) -> Reply {
    let Some(id) = param(params, "id") else {
        return missing("id");
    };
    let entities = Entities::load(lib);
    let (mut folder, children) = if let Some((a, albums)) = lib.artist(id) {
        let albums: Vec<Value> = albums.iter().map(|a| entities.album_folder(a)).collect();
        (entities.artist(&a, None), albums)
    } else if let Some((a, tracks)) = lib.album(id) {
        (entities.album_folder(&a), album_songs(&entities, tracks))
    } else {
        return fail(70, "Directory not found");
    };
    let mut directory = json!({ "child": children });
    for key in ["id", "name", "parent", "starred"] {
        if let Some(value) = folder.get_mut(key) {
            directory[key] = value.take();
        }
    }
    ok(json!({ "directory": directory }))
}

fn song(lib: &Library, params: &HashMap<String, String>) -> Reply {
    let Some(id) = param(params, "id") else {
        return missing("id");
    };
    let Some(t) = lib.track(id) else {
        return fail(70, "Song not found");
    };
    let entities = Entities::load(lib);
    ok(json!({ "song": entities.song(&t) }))
}

/// `search2` and `search3`: same results, except the shape of the albums. An
/// app copies the library with an empty query, page after page.
fn search<'a>(
    lib: &'a Library,
    params: &HashMap<String, String>,
    key: &str,
    album: AlbumShape<'a>,
) -> Reply {
    // some apps send two quote characters for an empty query
    let q = param(params, "query").unwrap_or("").trim_matches('"');
    let page = |kind: &str, default| {
        let offset = get_offset(params, &format!("{kind}Offset"));
        (offset, get_usize(params, &format!("{kind}Count"), default))
    };
    let (offset, count) = page("artist", 20);
    let artists = lib.search_artists(q, offset, count);
    let (offset, count) = page("album", 20);
    let albums = lib.search_albums(q, offset, count);
    let (offset, count) = page("song", 50);
    let songs = lib.search_tracks(q, offset, count);
    let entities = Entities::load(lib);
    ok(json!({ key: {
        "artist": artists.iter().map(|a| entities.artist(a, None)).collect::<Vec<_>>(),
        "album": albums.iter().map(|a| album(&entities, a)).collect::<Vec<_>>(),
        "song": songs.iter().map(|t| entities.song(t)).collect::<Vec<_>>(),
    } }))
}

fn songs_by_genre(lib: &Library, params: &HashMap<String, String>) -> Reply {
    let entities = Entities::load(lib);
    let genre = param(params, "genre").unwrap_or("");
    let offset = get_offset(params, "offset");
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

fn random_songs(lib: &Library, params: &HashMap<String, String>) -> Reply {
    let entities = Entities::load(lib);
    let size = get_usize(params, "size", 50);
    let (from, to) = (year(params, "fromYear"), year(params, "toYear"));
    let tracks = lib.random_tracks(param(params, "genre"), from, to, size);
    let songs: Vec<Value> = tracks.iter().map(|t| entities.song(t)).collect();
    ok(json!({ "randomSongs": { "song": songs } }))
}
