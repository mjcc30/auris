//! JSON serializers of Subsonic entities (child, album, artist, playlist).
//!
//! A field of the first protocol that Auris does not know is left out: a year
//! of 0 would be shown as a year. For the texts and lists OpenSubsonic added,
//! empty means "supported, nothing here", as its documentation asks.

use std::{cell::OnceCell, collections::HashMap};

use serde_json::{Value, json};

use auris_core::{Album, AlbumFacts, Artist, AudioFormat, Codec, FavKind, ReplayGain, Track};
use auris_library::Library;

use super::{stars::Stars, transcode::sound_kbps, util::suffix};

/// ISO 8601 date of a Unix timestamp, as the API wants them.
pub(super) fn iso_date(timestamp: i64) -> String {
    chrono::DateTime::from_timestamp(timestamp, 0)
        .unwrap_or_default()
        .to_rfc3339_opts(chrono::SecondsFormat::Secs, true)
}

/// Sets a field only if its value is known.
fn put(entity: &mut Value, key: &str, value: Option<impl Into<Value>>) {
    if let Some(value) = value {
        entity[key] = value.into();
    }
}

/// `[{ "name": … }]`, the shape of genres and record labels.
fn names<'a>(names: impl IntoIterator<Item = &'a str>) -> Value {
    names.into_iter().map(|n| json!({ "name": n })).collect()
}

/// Only what the tags say. Always sent, even empty: the specification asks it.
fn replay_gain(gains: &ReplayGain) -> Value {
    let mut v = json!({});
    put(&mut v, "trackGain", gains.track_gain);
    put(&mut v, "albumGain", gains.album_gain);
    put(&mut v, "trackPeak", gains.track_peak);
    put(&mut v, "albumPeak", gains.album_peak);
    v
}

/// Bits per sample. The index also has one for MP3, AAC…, which have none:
/// it is the size the decoder works with.
fn bit_depth(format: &AudioFormat) -> Option<u8> {
    use Codec::{Aiff, Alac, Ape, Flac, Wav, Wv};
    match format {
        AudioFormat::Pcm {
            bits,
            codec: Some(Flac | Alac | Wav | Aiff | Ape | Wv),
            ..
        } => Some(*bits),
        AudioFormat::Dsd { .. } => Some(1),
        _ => None,
    }
}

/// How a method shows an album: `Entities::album_entry` or `album_folder`.
pub(super) type AlbumShape<'a> = fn(&Entities<'a>, &Album) -> Value;

/// Serializes the songs, albums and artists of one answer, with what the
/// library knows about them: favorites, ids of their album and artist, dates.
pub(super) struct Entities<'a> {
    lib: &'a Library,
    stars: Stars,
    /// Filled by the library if a song needs it, see `Library::album_id_of`.
    album_ids: OnceCell<HashMap<String, String>>,
    /// Read at the first album: an answer without albums does not need it.
    album_facts: OnceCell<HashMap<String, AlbumFacts>>,
    /// Read at the first song.
    last_plays: OnceCell<HashMap<String, i64>>,
}

impl<'a> Entities<'a> {
    pub(super) fn load(lib: &'a Library) -> Self {
        Self {
            lib,
            stars: Stars::load(lib),
            album_ids: OnceCell::new(),
            album_facts: OnceCell::new(),
            last_plays: OnceCell::new(),
        }
    }

    /// `albumId`, `parent` and `artistId` are absent when the library has no
    /// such album or artist (all three are optional): an id always resolves.
    ///
    /// There is no `playCount`: the history only keeps 500 plays, the count
    /// would go down. `played` is absent for a song played before them.
    pub(super) fn song(&self, t: &Track) -> Value {
        let artist_id = self.lib.artist_id_by_name(&t.artist);
        let album_artist_id = if t.album_artist == t.artist {
            artist_id.clone()
        } else {
            self.lib.artist_id_by_name(&t.album_artist)
        };
        let genres = t.genre.as_deref().unwrap_or_default().split(';');
        let mut v = json!({
            "id": t.id,
            "title": t.title,
            "album": t.album,
            "artist": t.artist,
            "suffix": suffix(&t.uri),
            "contentType": crate::audio_content_type(&t.uri),
            "path": t.uri,
            "isDir": false,
            "type": "music",
            "created": iso_date(t.added_at),
            "mediaType": "song",
            "musicBrainzId": t.mb_track_id.as_deref().unwrap_or_default(),
            "isrc": t.isrc.iter().collect::<Vec<_>>(),
            "genres": names(genres.map(str::trim).filter(|g| !g.is_empty())),
            "artists": credit(&artist_id, &t.artist),
            "displayArtist": t.artist,
            "albumArtists": credit(&album_artist_id, &t.album_artist),
            "displayAlbumArtist": t.album_artist,
            "displayComposer": t.composer.as_deref().unwrap_or_default(),
            "replayGain": replay_gain(&t.replay_gain.unwrap_or_default()),
        });
        put(&mut v, "track", t.track_number);
        put(&mut v, "discNumber", t.disc_number);
        put(&mut v, "year", t.year);
        put(&mut v, "genre", t.genre.as_deref());
        put(&mut v, "duration", t.duration_secs.map(whole_seconds));
        put(&mut v, "size", t.size_bytes);
        // the picture is counted too: its size would cost a disk access per song
        let kbps = t.size_bytes.and_then(|len| sound_kbps(t, len, 0));
        put(&mut v, "bitRate", kbps);
        put(&mut v, "coverArt", t.has_cover.then_some(&*t.id));
        put(&mut v, "artistId", artist_id);
        if let Some(id) = self.lib.album_id_of(t, &self.album_ids) {
            v["parent"] = json!(id);
            v["albumId"] = json!(id);
        }
        if let Some(
            AudioFormat::Pcm {
                sample_rate,
                channels,
                ..
            }
            | AudioFormat::Dsd {
                sample_rate,
                channels,
            },
        ) = t.format
        {
            v["samplingRate"] = json!(sample_rate);
            v["channelCount"] = json!(channels);
        }
        put(&mut v, "bitDepth", t.format.as_ref().and_then(bit_depth));
        let plays = self.last_plays.get_or_init(|| self.lib.last_plays());
        put(&mut v, "played", plays.get(&t.id).map(|at| iso_date(*at)));
        self.stars.mark(FavKind::Track, &t.id, &mut v);
        v
    }

    /// `AlbumID3`. `created` is the date of the first track added; it is
    /// absent when the album has no track left (all retagged).
    pub(super) fn album(&self, a: &Album, songs: Option<Vec<Value>>) -> Value {
        let facts = self.album_facts.get_or_init(|| self.lib.album_facts());
        let facts = facts.get(&Track::album_key_for(&a.artist, &a.title));
        let genres = facts.map_or(&[][..], |f| &f.genres);
        let artist_id = self.lib.artist_id_by_name(&a.artist);
        let mut v = json!({
            "id": a.id,
            "name": a.title,
            "artist": a.artist,
            "songCount": a.track_count,
            "duration": whole_seconds(a.duration_secs),
            "genres": names(genres.iter().map(String::as_str)),
            "artists": credit(&artist_id, &a.artist),
            "displayArtist": a.artist,
            "recordLabels": names(a.label.as_deref()),
        });
        put(&mut v, "artistId", artist_id);
        put(&mut v, "coverArt", self.cover(&a.cover_track_id));
        put(&mut v, "year", a.year);
        put(&mut v, "genre", genres.first().map(String::as_str));
        put(&mut v, "created", facts.map(|f| iso_date(f.added_at)));
        let played = facts.and_then(|f| f.last_played);
        put(&mut v, "played", played.map(iso_date));
        self.stars.mark(FavKind::Album, &a.id, &mut v);
        put(&mut v, "song", songs);
        v
    }

    pub(super) fn album_entry(&self, a: &Album) -> Value {
        self.album(a, None)
    }

    /// The same album as a folder: the `Child` of the methods that do not
    /// organize the music by tags.
    pub(super) fn album_folder(&self, a: &Album) -> Value {
        let mut v = self.album(a, None);
        v["isDir"] = json!(true);
        v["title"] = json!(a.title);
        v["album"] = json!(a.title);
        v["mediaType"] = json!("album");
        let artist_id = v["artistId"].as_str().map(str::to_string);
        put(&mut v, "parent", artist_id);
        v
    }

    pub(super) fn artist(&self, a: &Artist, albums: Option<Vec<Value>>) -> Value {
        let mut v = json!({
            "id": a.id,
            "name": a.name,
            "albumCount": a.album_count,
        });
        put(&mut v, "coverArt", self.cover(&a.cover_track_id));
        self.stars.mark(FavKind::Artist, &a.id, &mut v);
        put(&mut v, "album", albums);
        v
    }

    /// The track whose picture stands for an album or an artist, if
    /// `getCoverArt` can answer it: a full disk or a damaged file costs the
    /// picture, not the track.
    fn cover<'t>(&self, track_id: &'t Option<String>) -> Option<&'t str> {
        let stored = |id: &&str| self.lib.has_cover_stored(id);
        track_id.as_deref().filter(stored)
    }
}

/// List of artists: empty for one without an entry, whose name is still in
/// `displayArtist`. Only album artists have an entry.
fn credit(id: &Option<String>, name: &str) -> Value {
    let artist = |id| json!({ "id": id, "name": name });
    id.iter().map(artist).collect()
}

fn whole_seconds(secs: f64) -> u64 {
    secs.round() as u64
}

/// `tracks`: the resolved content, as clients see it.
pub(super) fn playlist_json(p: &auris_core::Playlist, tracks: &[Track]) -> Value {
    let duration: f64 = tracks.iter().filter_map(|t| t.duration_secs).sum();
    let changed = match p.rules {
        // its content follows the library and nothing dates that: "now", so
        // that no app keeps an old copy
        Some(_) => chrono::Utc::now().timestamp(),
        None => p.changed_at.unwrap_or(p.created_at),
    };
    json!({
        "id": p.id,
        "name": p.name,
        "songCount": tracks.len(),
        "duration": whole_seconds(duration),
        "owner": "auris",
        "public": false,
        "created": iso_date(p.created_at),
        "changed": iso_date(changed),
    })
}
