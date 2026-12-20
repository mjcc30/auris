//! JSON serializers of Subsonic entities (child, album, artist, playlist).

use serde_json::{Value, json};

use super::util::suffix;

pub(super) fn child(t: &auris_core::Track) -> Value {
    let ext = suffix(&t.uri);
    json!({
        "id": t.id,
        "parent": t.album_key,
        "title": t.title,
        "album": t.album,
        "artist": t.artist,
        "track": t.track_number.unwrap_or(0),
        "discNumber": t.disc_number.unwrap_or(1),
        "year": t.year.unwrap_or(0),
        "genre": t.genre,
        "duration": t.duration_secs.unwrap_or(0.0).round() as u64,
        "size": t.size_bytes.unwrap_or(0),
        "suffix": ext,
        "contentType": crate::audio_content_type(&t.uri),
        "path": t.uri.clone(),
        "isDir": false,
        "type": "music",
        "albumId": t.album_key,
        "artistId": t.artist_key,
        "coverArt": if t.has_cover { json!(t.id) } else { Value::Null },
        "created": t.added_at,
    })
}

pub(super) fn album_json(a: &auris_core::Album, songs: Option<Vec<Value>>) -> Value {
    let mut v = json!({
        "id": a.id,
        "name": a.title,
        "artist": a.artist,
        "artistId": a.artist.to_lowercase(),
        "coverArt": a.cover_track_id,
        "songCount": a.track_count,
        "duration": a.duration_secs.round() as u64,
        "year": a.year.unwrap_or(0),
        "created": 0,
    });
    if let Some(songs) = songs {
        v["song"] = json!(songs);
    }
    v
}

pub(super) fn artist_json(a: &auris_core::Artist, albums: Option<Vec<Value>>) -> Value {
    let mut v = json!({
        "id": a.id,
        "name": a.name,
        "albumCount": a.album_count,
    });
    if let Some(albums) = albums {
        v["album"] = json!(albums);
    }
    v
}

pub(super) fn playlist_json(p: &auris_core::Playlist, entries: Option<Vec<Value>>) -> Value {
    let mut v = json!({
        "id": p.id,
        "name": p.name,
        "songCount": p.track_ids.len(),
        "duration": 0,
        "owner": "auris",
        "public": false,
        "created": p.created_at,
    });
    if let Some(entries) = entries {
        v["entry"] = json!(entries);
    }
    v
}
