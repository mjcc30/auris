//! Track info and lyrics routes: `GET /api/infos/{id}` and
//! `GET /api/lyrics/{id}` (and `/api/track_lyrics/{id}`), extracted from
//! lib.rs to keep source files under the 500-line rule (#833).
//!
//! A track played from a source (Spotify link, direct URL) is deliberately
//! not recorded in the library (#777): these routes fall back to the
//! engine's current or queued track with the same id (#833), answering
//! from what the server already knows — never probing the stream, never
//! searching, never writing to the library.

use axum::{
    Json, Router,
    extract::{Path, Query, State},
    routing::get,
};

use auris_core::{AurisError, Track, lyrics};
use auris_player::{TrackMeta, probe_meta_with_path};

use auris_sources::lrclib;

use crate::library_routes::cover_url;
use crate::util::{http_get, http_get_async, urlencode};
use crate::{ApiError, ApiResult, AppState, lastfm};

pub(crate) fn router() -> Router<AppState> {
    Router::new()
        .route("/api/lyrics/lookup", get(lookup_lyrics))
        .route("/api/lyrics/{track_id}", get(get_lyrics))
        // alias explicitly named in ticket #102
        .route("/api/track_lyrics/{track_id}", get(get_lyrics))
        .route("/api/infos/{track_id}", get(get_infos))
}

/// Track for the info/lyrics routes: the library copy first, else the
/// current or queued track of the engine with the same id (#833) — a track
/// played from a source (Spotify, direct URL) is deliberately not recorded
/// in the library (#777). The bool tells whether it is a library track.
fn find_track(s: &AppState, track_id: &str) -> Option<(Track, bool)> {
    if let Some(t) = s.library.track(track_id) {
        return Some((t, true));
    }
    let st = s.engine.state();
    if let Some(c) = &st.current
        && c.id == track_id
    {
        return Some((c.clone(), false));
    }
    st.queue
        .iter()
        .find(|t| t.id == track_id)
        .cloned()
        .map(|t| (t, false))
}

/// Probes a track's embedded metadata (blocking probe, delegated).
async fn probe_track_meta(s: &AppState, t: &Track) -> ApiResult<TrackMeta> {
    let reader = s.sources.open_uri(&t.uri).await?;
    let ext = t
        .uri
        .rsplit('.')
        .next()
        .unwrap_or("")
        .split(['?', '#'])
        .next()
        .unwrap_or("")
        .to_string();
    let (sources, uri) = (s.sources.clone(), t.uri.clone());
    tokio::task::spawn_blocking(move || {
        // Local path if available: ffprobe reads the file directly (#54).
        let local_path = sources.local_path_for_uri(&uri);
        probe_meta_with_path(reader, &ext, local_path).map(|(m, _, _)| m)
    })
    .await
    .map_err(|e| AurisError::other(format!("join sonde: {e}")))?
    .map_err(ApiError)
}

/// GET /api/lyrics/{track_id} — lyrics of a track.
/// Source 1: embedded tag (USLT/LYRICS, often in LRC format).
/// Source 2: lrclib.net (exact match then search).
/// Response: { track_id, source: "tag"|"lrclib"|"none", plain, synced: [[secs, line], ...] }.
pub(crate) async fn get_lyrics(
    State(s): State<AppState>,
    Path(track_id): Path<String>,
) -> ApiResult<Json<serde_json::Value>> {
    let Some((t, in_library)) = find_track(&s, &track_id) else {
        return Err(AurisError::TrackNotFound(track_id.clone()).into());
    };
    if !in_library {
        // Out-of-library track (Spotify, direct URL, …): never probe the
        // stream (opening it would resolve, search or run yt-dlp) and
        // never query lrclib — an empty answer, not an error (#833).
        return Ok(Json(serde_json::json!({
            "track_id": track_id,
            "source": "none",
            "plain": serde_json::Value::Null,
            "synced": Vec::<serde_json::Value>::new(),
        })));
    }
    let meta = probe_track_meta(&s, &t).await?;
    if let Some(raw) = meta.lyrics.filter(|l| !l.trim().is_empty()) {
        return Ok(Json(serde_json::json!({
            "track_id": track_id,
            "source": "tag",
            "plain": lyrics::plain_text(&raw),
            "synced": lyrics::parse_lrc(&raw),
        })));
    }
    let title = meta
        .title
        .filter(|v| !v.is_empty())
        .unwrap_or_else(|| t.title.clone());
    let artist = meta
        .artist
        .filter(|v| !v.is_empty())
        .unwrap_or_else(|| t.artist.clone());
    let album = meta
        .album
        .filter(|v| !v.is_empty())
        .unwrap_or_else(|| t.album.clone());
    let duration = meta
        .duration_secs
        .or(t.duration_secs)
        .map(|d| d.round() as u64)
        .unwrap_or(0);
    let hit = lrclib_find(&s, artist, title, album, duration).await;
    Ok(Json(lrclib_answer(track_id.into(), hit)))
}

/// Runs the blocking lrclib lookup off the tokio executor.
async fn lrclib_find(
    s: &AppState,
    artist: String,
    title: String,
    album: String,
    duration: u64,
) -> Option<lrclib::Hit> {
    let s = s.clone();
    tokio::task::spawn_blocking(move || {
        lrclib::find(|url| http_get(&s, url), &artist, &title, &album, duration)
    })
    .await
    .ok()
    .flatten()
}

/// JSON answer of the lyrics routes for an lrclib result (`None` = no lyrics).
fn lrclib_answer(track_id: serde_json::Value, hit: Option<lrclib::Hit>) -> serde_json::Value {
    let Some((synced_raw, plain_raw)) = hit else {
        return serde_json::json!({
            "track_id": track_id,
            "source": "none",
            "plain": serde_json::Value::Null,
            "synced": Vec::<serde_json::Value>::new(),
        });
    };
    let plain = plain_raw
        .filter(|p| !p.trim().is_empty())
        .or_else(|| synced_raw.as_deref().map(lyrics::plain_text))
        .unwrap_or_default();
    let synced = synced_raw
        .as_deref()
        .map(lyrics::parse_lrc)
        .unwrap_or_default();
    serde_json::json!({
        "track_id": track_id,
        "source": "lrclib",
        "plain": plain,
        "synced": synced,
    })
}

/// Query of `GET /api/lyrics/lookup`.
#[derive(serde::Deserialize)]
pub(crate) struct LookupQuery {
    #[serde(default)]
    artist: String,
    #[serde(default)]
    title: String,
}

/// GET /api/lyrics/lookup?artist=&title= — lyrics by artist and title, for a
/// live stream whose ICY title is known (#672). Same shape as
/// `/api/lyrics/{id}` with `track_id: null`; lrclib only, nothing is probed.
pub(crate) async fn lookup_lyrics(
    State(s): State<AppState>,
    Query(q): Query<LookupQuery>,
) -> Json<serde_json::Value> {
    let (artist, title) = (q.artist.trim(), q.title.trim());
    let hit = if artist.is_empty() || title.is_empty() {
        None
    } else {
        lrclib_find(&s, artist.into(), title.into(), String::new(), 0).await
    };
    Json(lrclib_answer(serde_json::Value::Null, hit))
}

/// GET /api/infos/{track_id} — current playback info: track metadata,
/// album, embedded comment and Wikipedia bio of the artist (sled cache).
pub(crate) async fn get_infos(
    State(s): State<AppState>,
    Path(track_id): Path<String>,
) -> ApiResult<Json<serde_json::Value>> {
    let Some((t, in_library)) = find_track(&s, &track_id) else {
        return Err(AurisError::TrackNotFound(track_id.clone()).into());
    };
    if !in_library {
        // Out-of-library track: answer from what the server already knows
        // (the engine's copy of the track). Never probe the stream, never
        // search, never write to the library (#833); the bio comes from
        // the sled cache only (read-only), so « Artiste inconnu » never
        // triggers a Wikipedia query.
        let (bio, bio_source) = match s.library.bio_get(&t.artist_key) {
            Some(b) => (Some(b), "cache"),
            None => (None, "none"),
        };
        return Ok(Json(serde_json::json!({
            "track_id": track_id,
            "title": t.title,
            "artist": t.artist,
            "album": t.album,
            "album_artist": t.album_artist,
            "track_number": t.track_number,
            "disc_number": t.disc_number,
            "year": t.year,
            "genre": t.genre,
            "duration_secs": t.duration_secs,
            "format": t.format,
            // BPM estimated at playback time (embedded analysis, automix #121) if known
            "bpm": s.engine.bpm_of(&t.uri),
            "comment": serde_json::Value::Null,
            // extended credits (#73), read at scan time and stored on the track
            "composer": t.composer,
            "producer": t.producer,
            "label": t.label,
            "publisher": t.publisher,
            "isrc": t.isrc,
            "copyright": t.copyright,
            "lyrics_embedded": t.lyrics.is_some(),
            "album_info": serde_json::Value::Null,
            "bio": bio,
            "bio_source": bio_source,
            "musicbrainz": serde_json::Value::Null,
        })));
    }
    let meta = probe_track_meta(&s, &t).await?;
    let album = s
        .library
        .album_id_of(&t, &Default::default())
        .and_then(|id| s.library.albums().into_iter().find(|a| a.id == id));
    let artist_name = meta
        .album_artist
        .clone()
        .filter(|v| !v.is_empty())
        .or_else(|| meta.artist.clone().filter(|v| !v.is_empty()))
        .filter(|v| v != "Artiste inconnu")
        .unwrap_or_else(|| t.album_artist.clone());
    // Wikipedia bio: sled cache first, otherwise fr then en
    let (bio, bio_source) = match s.library.bio_get(&t.artist_key) {
        Some(b) => (Some(b), "cache"),
        None => {
            let enc = urlencode(&artist_name);
            let mut found = None;
            for lang in ["fr", "en"] {
                let url = format!("https://{lang}.wikipedia.org/api/rest_v1/page/summary/{enc}");
                if let Some(extract) = http_get_async(&s, &url)
                    .await
                    .and_then(|body| serde_json::from_str::<serde_json::Value>(&body).ok())
                    .and_then(|v| {
                        v.get("extract")
                            .and_then(|x| x.as_str())
                            .map(str::to_string)
                    })
                    .filter(|x| !x.trim().is_empty())
                {
                    let _ = s.library.bio_set(&t.artist_key, &extract);
                    found = Some(extract);
                    break;
                }
            }
            match found {
                Some(b) => (Some(b), "wikipedia"),
                None => (None, "none"),
            }
        }
    };
    Ok(Json(serde_json::json!({
        "track_id": track_id,
        "title": t.title,
        "artist": t.artist,
        "album": t.album,
        "album_artist": artist_name,
        "track_number": t.track_number,
        "disc_number": t.disc_number,
        "year": t.year,
        "genre": t.genre,
        "duration_secs": t.duration_secs,
        "format": t.format,
        // BPM estimated at playback time (embedded analysis, automix #121) if known
        "bpm": s.engine.bpm_of(&t.uri),
        "comment": meta.comment,
        // extended credits (#73), read at scan time and stored on the track
        "composer": t.composer,
        "producer": t.producer,
        "label": t.label,
        "publisher": t.publisher,
        "isrc": t.isrc,
        "copyright": t.copyright,
        "lyrics_embedded": t.lyrics.is_some(),
        "album_info": album.as_ref().map(|a| serde_json::json!({
            "id": a.id,
            "title": a.title,
            "artist": a.artist,
            "year": a.year,
            "track_count": a.track_count,
            "duration_secs": a.duration_secs,
            "label": a.label,
            "publisher": a.publisher,
            "copyright": a.copyright,
            "cover_url": cover_url(&s, a.cover_track_id.as_ref()),
        })),
        "bio": bio,
        "bio_source": bio_source,
        // MusicBrainz entry (#26): tagged MBID or artist+title search (10 min cache)
        "musicbrainz": if lastfm::mb_enabled(&s) {
            lastfm::mb_cache(&s).ficha(&t).await
        } else {
            serde_json::Value::Null
        },
    })))
}
