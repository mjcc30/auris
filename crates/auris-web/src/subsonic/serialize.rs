//! JSON serializers of Subsonic entities (child, album, artist, playlist).

use std::{cell::OnceCell, collections::HashMap};

use serde_json::{Value, json};

use auris_core::{Album, Artist, FavKind, Track};
use auris_library::Library;

use super::{stars::Stars, util::suffix};

/// ISO 8601 date of a Unix timestamp, as the API wants them.
fn iso_date(timestamp: i64) -> String {
    chrono::DateTime::from_timestamp(timestamp, 0)
        .unwrap_or_default()
        .to_rfc3339_opts(chrono::SecondsFormat::Secs, true)
}

/// Serializes the songs, albums and artists of one answer, with what the
/// library knows about them: favorites, ids of their album and artist, dates.
pub(super) struct Entities<'a> {
    lib: &'a Library,
    stars: Stars,
    /// Filled by the library if a song needs it, see `Library::album_id_of`.
    album_ids: OnceCell<HashMap<String, String>>,
    /// Read at the first album: an answer without albums does not need it.
    album_dates: OnceCell<HashMap<String, i64>>,
}

impl<'a> Entities<'a> {
    pub(super) fn load(lib: &'a Library) -> Self {
        Self {
            lib,
            stars: Stars::load(lib),
            album_ids: OnceCell::new(),
            album_dates: OnceCell::new(),
        }
    }

    /// `albumId`, `parent` and `artistId` are absent when the library has no
    /// such album or artist (all three are optional): an id always resolves.
    pub(super) fn song(&self, t: &Track) -> Value {
        let ext = suffix(&t.uri);
        let mut v = json!({
            "id": t.id,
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
            "coverArt": if t.has_cover { json!(t.id) } else { Value::Null },
            "created": iso_date(t.added_at),
        });
        if let Some(id) = self.lib.album_id_of(t, &self.album_ids) {
            v["parent"] = json!(id);
            v["albumId"] = json!(id);
        }
        if let Some(id) = self.lib.artist_id_by_name(&t.artist) {
            v["artistId"] = json!(id);
        }
        self.stars.mark(FavKind::Track, &t.id, &mut v);
        v
    }

    /// `created` is the date of the first track added; it is absent when the
    /// album has no track left (all retagged).
    pub(super) fn album(&self, a: &Album, songs: Option<Vec<Value>>) -> Value {
        let mut v = json!({
            "id": a.id,
            "name": a.title,
            // required by `Child`, the type of the albums of getStarred
            "title": a.title,
            "isDir": true,
            "artist": a.artist,
            "coverArt": a.cover_track_id,
            "songCount": a.track_count,
            "duration": a.duration_secs.round() as u64,
            "year": a.year.unwrap_or(0),
        });
        if let Some(id) = self.lib.artist_id_by_name(&a.artist) {
            v["artistId"] = json!(id);
        }
        let dates = self.album_dates.get_or_init(|| self.lib.album_dates());
        if let Some(added_at) = dates.get(&Track::album_key_for(&a.artist, &a.title)) {
            v["created"] = json!(iso_date(*added_at));
        }
        self.stars.mark(FavKind::Album, &a.id, &mut v);
        if let Some(songs) = songs {
            v["song"] = json!(songs);
        }
        v
    }

    pub(super) fn artist(&self, a: &Artist, albums: Option<Vec<Value>>) -> Value {
        let mut v = json!({
            "id": a.id,
            "name": a.name,
            "albumCount": a.album_count,
        });
        self.stars.mark(FavKind::Artist, &a.id, &mut v);
        if let Some(albums) = albums {
            v["album"] = json!(albums);
        }
        v
    }
}

/// `tracks`: the resolved content, as clients see it.
pub(super) fn playlist_json(p: &auris_core::Playlist, tracks: &[Track]) -> Value {
    let duration: f64 = tracks.iter().filter_map(|t| t.duration_secs).sum();
    json!({
        "id": p.id,
        "name": p.name,
        "songCount": tracks.len(),
        "duration": duration.round() as u64,
        "owner": "auris",
        "public": false,
        "created": iso_date(p.created_at),
    })
}
