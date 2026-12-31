//! Jamendo JSON -> browse entries.

use auris_core::{BrowseEntry, EntryMeta};
use serde_json::Value;

use super::api::*;
use crate::make_uri;

/// What only the parent of embedded tracks says about them (#1138).
#[derive(Default)]
pub(super) struct Parent<'a> {
    artist: Option<&'a str>,
    album: Option<&'a str>,
    image: Option<&'a str>,
    /// In a playlist, `position` is the place in the list, not in the album.
    playlist: bool,
}

/// An album of `albums/tracks`: its tracks name neither it nor its artist.
pub(super) fn album_parent(r: &Value) -> Parent<'_> {
    Parent {
        artist: get_str(r, "artist_name"),
        album: get_str(r, "name"),
        image: get_str(r, "image"),
        playlist: false,
    }
}

/// An artist of `artists/tracks`.
pub(super) fn artist_parent(r: &Value) -> Parent<'_> {
    Parent {
        artist: get_str(r, "name"),
        ..Parent::default()
    }
}

/// A playlist of `playlists/tracks`.
pub(super) fn playlist_parent(_: &Value) -> Parent<'_> {
    Parent {
        playlist: true,
        ..Parent::default()
    }
}

/// A number given as one (`/tracks/`) or as a text (embedded tracks).
fn number(t: &Value, key: &str) -> Option<f64> {
    let v = t.get(key)?;
    v.as_f64().or_else(|| v.as_str()?.parse().ok())
}

/// A Jamendo track = one playable entry (`track/<id>`), full MP3 stream on open.
pub(super) fn track_entry(src_id: &str, t: &Value) -> Option<BrowseEntry> {
    track_entry_in(src_id, t, &Parent::default())
}

/// Same for a track embedded in its parent.
pub(super) fn track_entry_in(src_id: &str, t: &Value, parent: &Parent) -> Option<BrowseEntry> {
    let id = get_str(t, "id")?;
    let title = get_str(t, "name").unwrap_or("Piste");
    let said = |key| get_str(t, key).filter(|s| !s.is_empty());
    let artist = said("artist_name").or(parent.artist).unwrap_or("");
    let picture = said("image").or(said("album_image")).or(parent.image);
    crate::cache::put_cover("jamendo", id, picture);
    let name = if artist.is_empty() {
        title.to_string()
    } else {
        format!("{artist} — {title}")
    };
    // List/search payloads already carry the signed `audio` URL: cache it so
    // that open() needs no API round-trip at play time (#318).
    if let Some(audio) = get_str(t, "audio").filter(|a| !a.trim().is_empty()) {
        crate::cache::put("jamendo", &audio_cache_key(id), audio);
    }
    Some(BrowseEntry {
        name,
        uri: make_uri(src_id, &format!("track/{id}")),
        is_dir: false,
        size: None,
        format: None,
        is_audio: true,
        meta: Some(EntryMeta {
            title: title.to_string(),
            artist: artist.to_string(),
            album: said("album_name")
                .or(parent.album)
                .unwrap_or("")
                .to_string(),
            duration_secs: number(t, "duration").filter(|d| *d > 0.0),
            track_number: number(t, "position")
                .filter(|_| !parent.playlist)
                .map(|n| n as u32),
            year: None,
            external_url: None,
        }),
    })
}

/// Navigation directory.
pub(super) fn dir_entry(src_id: &str, rel: &str, name: &str) -> BrowseEntry {
    BrowseEntry {
        name: name.to_string(),
        uri: make_uri(src_id, rel),
        is_dir: true,
        size: None,
        format: None,
        is_audio: false,
        meta: None,
    }
}

/// Album dir: `album/<id>`, label "artist — album".
pub(super) fn album_dir(src_id: &str, a: &Value) -> Option<BrowseEntry> {
    let id = get_str(a, "id")?;
    let name = get_str(a, "name").unwrap_or("Album");
    let artist = get_str(a, "artist_name").unwrap_or("");
    let label = if artist.is_empty() {
        name.to_string()
    } else {
        format!("{artist} — {name}")
    };
    Some(dir_entry(src_id, &format!("album/{id}"), &label))
}

/// Artist dir: `artist/<id>`.
pub(super) fn artist_dir(src_id: &str, a: &Value) -> Option<BrowseEntry> {
    let id = get_str(a, "id")?;
    let name = get_str(a, "name").unwrap_or("Artiste");
    Some(dir_entry(src_id, &format!("artist/{id}"), name))
}

/// Genre dir: `genre/<tag>` (`name` field of /tags/).
pub(super) fn genre_dir(src_id: &str, g: &Value) -> Option<BrowseEntry> {
    let tag = get_str(g, "name").filter(|s| !s.is_empty())?;
    Some(dir_entry(src_id, &format!("genre/{}", pct(tag)), tag))
}

/// Playlist dir: `playlist/<id>`, label "user — title" when possible.
pub(super) fn playlist_dir(src_id: &str, p: &Value) -> Option<BrowseEntry> {
    let id = get_str(p, "id")?;
    let name = get_str(p, "name").unwrap_or("Playlist");
    let user = get_str(p, "user_name").unwrap_or("");
    let label = if user.is_empty() {
        name.to_string()
    } else {
        format!("{user} — {name}")
    };
    Some(dir_entry(src_id, &format!("playlist/{id}"), &label))
}

/// Tracks embedded in `results[*].tracks`, each with what its parent says.
pub(super) fn embedded_entries(
    src_id: &str,
    body: &Value,
    parent: fn(&Value) -> Parent<'_>,
) -> Vec<BrowseEntry> {
    let mut out = Vec::new();
    for result in results_of(body) {
        let parent = parent(&result);
        let tracks = result.get("tracks").and_then(Value::as_array);
        let tracks = tracks.into_iter().flatten();
        out.extend(tracks.filter_map(|t| track_entry_in(src_id, t, &parent)));
    }
    out
}
