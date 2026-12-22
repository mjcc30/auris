//! JSON serializers of Subsonic entities (child, album, artist, playlist).

use serde_json::{Value, json};

use auris_core::FavKind;

use super::{stars::Stars, util::suffix};

pub(super) fn child(t: &auris_core::Track, stars: &Stars) -> Value {
    let ext = suffix(&t.uri);
    let mut v = json!({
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
    });
    stars.mark(FavKind::Track, &t.id, &mut v);
    v
}

pub(super) fn album_json(a: &auris_core::Album, songs: Option<Vec<Value>>, stars: &Stars) -> Value {
    let mut v = json!({
        "id": a.id,
        "name": a.title,
        // required by `Child`, the type of the albums of getStarred
        "title": a.title,
        "isDir": true,
        "artist": a.artist,
        "artistId": a.artist.to_lowercase(),
        "coverArt": a.cover_track_id,
        "songCount": a.track_count,
        "duration": a.duration_secs.round() as u64,
        "year": a.year.unwrap_or(0),
        "created": 0,
    });
    stars.mark(FavKind::Album, &a.id, &mut v);
    if let Some(songs) = songs {
        v["song"] = json!(songs);
    }
    v
}

pub(super) fn artist_json(
    a: &auris_core::Artist,
    albums: Option<Vec<Value>>,
    stars: &Stars,
) -> Value {
    let mut v = json!({
        "id": a.id,
        "name": a.name,
        "albumCount": a.album_count,
    });
    stars.mark(FavKind::Artist, &a.id, &mut v);
    if let Some(albums) = albums {
        v["album"] = json!(albums);
    }
    v
}

/// `tracks`: the resolved content, as clients see it.
pub(super) fn playlist_json(p: &auris_core::Playlist, tracks: &[auris_core::Track]) -> Value {
    let duration: f64 = tracks.iter().filter_map(|t| t.duration_secs).sum();
    let created = chrono::DateTime::from_timestamp(p.created_at, 0).unwrap_or_default();
    json!({
        "id": p.id,
        "name": p.name,
        "songCount": tracks.len(),
        "duration": duration.round() as u64,
        "owner": "auris",
        "public": false,
        "created": created.to_rfc3339_opts(chrono::SecondsFormat::Secs, true),
    })
}
