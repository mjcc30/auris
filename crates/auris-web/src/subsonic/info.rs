//! `getArtistInfo(2)`, `getAlbumInfo(2)`, `getSimilarSongs(2)`, `getTopSongs`
//! (#1086).
//!
//! An app asks the information of every artist and album while it copies the
//! library: these answer from what Auris already knows, never from outside.
//! The pictures are public addresses found earlier: an address of this server
//! would need the access token.

use auris_core::{Album, Artist};
use auris_library::Library;
use serde_json::{Value, json};

use super::{
    handlers::Call,
    reply::{Reply, fail, missing, ok},
    serialize::Entities,
    util::{get_usize, param},
};
use crate::{artistinfo, artwork, mix};

pub(super) async fn answer(call: &Call<'_>) -> Option<Reply> {
    Some(match call.method {
        "getArtistInfo" => artist_info(call, "artistInfo"),
        "getArtistInfo2" => artist_info(call, "artistInfo2"),
        "getAlbumInfo" | "getAlbumInfo2" => album_info(call),
        "getSimilarSongs" => similar(call, "similarSongs").await,
        "getSimilarSongs2" => similar(call, "similarSongs2").await,
        "getTopSongs" => top(call),
        _ => return None,
    })
}

/// Whether the settings allow asking other services about the music.
fn discovery(call: &Call) -> bool {
    let settings = call.state.settings.read();
    let settings = settings.unwrap_or_else(|e| e.into_inner());
    settings.sources.metadata_discovery
}

/// The artist of `id`: an artist, or an album or a song of theirs.
fn artist_of(lib: &Library, id: &str) -> Option<Artist> {
    let by_name = |name: &str| lib.artist(&lib.artist_id_by_name(name)?);
    let found = lib
        .artist(id)
        .or_else(|| by_name(&lib.album(id)?.0.artist))
        .or_else(|| by_name(&lib.track(id)?.album_artist));
    found.map(|(artist, _)| artist)
}

fn album_of(lib: &Library, id: &str) -> Option<Album> {
    let of_song = || {
        let album = lib.album_id_of(&lib.track(id)?, &Default::default())?;
        lib.album(&album)
    };
    lib.album(id).or_else(of_song).map(|(album, _)| album)
}

fn pictures(info: &mut Value, url: Option<String>) {
    if let Some(url) = url {
        for key in ["smallImageUrl", "mediumImageUrl", "largeImageUrl"] {
            info[key] = json!(url);
        }
    }
}

fn artist_info(call: &Call, key: &str) -> Reply {
    let lib = &call.state.library;
    let Some(id) = param(call.params, "id") else {
        return missing("id");
    };
    let Some(artist) = artist_of(lib, id) else {
        return fail(70, "Artist not found");
    };
    let mut info = json!({});
    if let Some(bio) = lib.bio_get(&artist.name.to_lowercase()) {
        info["biography"] = json!(bio);
    }
    if let Some(mbid) = artistinfo::cached_mbid(&artist.name) {
        info["musicBrainzId"] = json!(mbid);
    }
    if discovery(call) {
        pictures(&mut info, artwork::cached_artist_image(&artist.name));
    }
    let count = get_usize(call.params, "count", 20);
    if count > 0 {
        let entities = Entities::load(lib);
        let similar: Vec<Value> = mix::cached_similar(&artist.name)
            .iter()
            .filter_map(|name| lib.artist(&lib.artist_id_by_name(name)?))
            .take(count)
            .map(|(a, _)| entities.artist(&a, None))
            .collect();
        if !similar.is_empty() {
            info["similarArtist"] = json!(similar);
        }
    }
    ok(json!({ key: info }))
}

fn album_info(call: &Call) -> Reply {
    let Some(id) = param(call.params, "id") else {
        return missing("id");
    };
    let Some(album) = album_of(&call.state.library, id) else {
        return fail(70, "Album not found");
    };
    let mut info = json!({});
    if discovery(call) {
        pictures(
            &mut info,
            artwork::cached_album_image(&album.title, &album.artist),
        );
    }
    ok(json!({ "albumInfo": info }))
}

/// The instant mix of Auris, from a song, an album or an artist.
async fn similar(call: &Call<'_>, key: &str) -> Reply {
    let lib = &call.state.library;
    let Some(id) = param(call.params, "id") else {
        return missing("id");
    };
    let kind = if lib.track(id).is_some() {
        "track"
    } else if lib.album(id).is_some() {
        "album"
    } else if lib.artist(id).is_some() {
        "artist"
    } else {
        return fail(70, "Not found");
    };
    let count = get_usize(call.params, "count", 50).min(500);
    let lookup = discovery(call);
    let tracks = match mix::build_mix(call.state, kind, id, count, lookup).await {
        Ok((tracks, ..)) => tracks,
        // only if it left the library since
        Err(_) => return fail(70, "Not found"),
    };
    let entities = Entities::load(lib);
    let songs: Vec<Value> = tracks
        .iter()
        .take(count)
        .map(|t| entities.song(t))
        .collect();
    ok(json!({ key: { "song": songs } }))
}

fn top(call: &Call) -> Reply {
    let Some(artist) = param(call.params, "artist") else {
        return missing("artist");
    };
    let lib = &call.state.library;
    let entities = Entities::load(lib);
    let songs: Vec<Value> = lib
        .top_tracks(artist, get_usize(call.params, "count", 50))
        .iter()
        .map(|t| entities.song(t))
        .collect();
    ok(json!({ "topSongs": { "song": songs } }))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_picture_fills_the_three_sizes() {
        let mut info = json!({});
        pictures(&mut info, None);
        assert_eq!(info, json!({}));
        pictures(&mut info, Some("https://x/a.jpg".into()));
        let url = "https://x/a.jpg";
        let want = json!({ "smallImageUrl": url, "mediumImageUrl": url, "largeImageUrl": url });
        assert_eq!(info, want);
    }
}
