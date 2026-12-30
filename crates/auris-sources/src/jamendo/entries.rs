//! Jamendo JSON -> browse entries.

use auris_core::BrowseEntry;
use serde_json::Value;

use super::api::*;
use crate::make_uri;

/// A Jamendo track = one playable entry (`track/<id>`), full MP3 stream on open.
pub(super) fn track_entry(src_id: &str, t: &Value) -> Option<BrowseEntry> {
    track_entry_artist(src_id, t, None)
}

/// Same with an artist-name fallback (tracks embedded in artists/tracks, albums/tracks).
pub(super) fn track_entry_artist(
    src_id: &str,
    t: &Value,
    artist_fallback: Option<&str>,
) -> Option<BrowseEntry> {
    let id = get_str(t, "id")?;
    let title = get_str(t, "name").unwrap_or("Piste");
    let artist = get_str(t, "artist_name")
        .filter(|s| !s.is_empty())
        .or(artist_fallback)
        .unwrap_or("");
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
        meta: None,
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

/// Embedded tracks of an album/artist/playlist result, with artist fallback.
pub(super) fn embedded_tracks_named(
    src_id: &str,
    body: &Value,
    artist_fallback: Option<&str>,
) -> Vec<BrowseEntry> {
    embedded_tracks(body)
        .iter()
        .filter_map(|t| track_entry_artist(src_id, t, artist_fallback))
        .collect()
}
