//! Library routes: tracks, facets, stats, loudness, albums, artists, scan, covers.

use axum::{
    Json, Router,
    extract::{Path, Query, State},
    http::{StatusCode, header},
    response::{IntoResponse, Response},
    routing::{get, post},
};
use serde::Deserialize;

use auris_core::{AurisError, LibraryStats, Track, contain};

use crate::{ApiError, ApiResult, AppState};

pub(crate) fn router() -> Router<AppState> {
    Router::new()
        .route("/api/library/tracks", get(get_tracks))
        .route("/api/library/tracks/page", get(get_tracks_page))
        .route("/api/library/tracks/{id}", get(get_track))
        .route("/api/library/facets", get(get_facets))
        .route("/api/library/stats", get(get_library_stats))
        .route("/api/library/loudness/scan", post(post_loudness_scan))
        .route("/api/library/loudness/{id}", get(get_loudness))
        .route("/api/library/albums", get(get_albums))
        .route("/api/library/albums/{id}", get(get_album))
        .route("/api/library/artists", get(get_artists))
        .route("/api/library/artists/{id}", get(get_artist))
        .route("/api/library/cover/{track_id}", get(get_cover))
        .route("/api/library/scan", post(post_scan))
        .route("/api/library/scan/status", get(get_scan_status))
}

#[derive(Deserialize)]
struct ScanBody {
    source_id: Option<String>,
}

async fn get_tracks(
    State(s): State<AppState>,
    Query(q): Query<std::collections::HashMap<String, String>>,
) -> Json<Vec<Track>> {
    let genre = q.get("genre").map(|s| s.as_str());
    let decade = q.get("decade").and_then(|d| d.parse::<u32>().ok());
    // Lightweight list: embedded lyrics stay on the individual route (#73).
    let mut tracks = s.library.tracks_filtered(genre, decade);
    for t in &mut tracks {
        t.lyrics = None;
    }
    Json(tracks)
}

/// `GET /api/library/tracks/page?limit&offset&q&genre&decade` — track page with total
/// (`{total, items}`), for a smooth Tracks tab even with tens of thousands of
/// tracks (#89). Embedded lyrics are removed from the list.
async fn get_tracks_page(
    State(s): State<AppState>,
    Query(q): Query<std::collections::HashMap<String, String>>,
) -> Json<serde_json::Value> {
    let limit = q
        .get("limit")
        .and_then(|l| l.parse::<usize>().ok())
        .unwrap_or(200)
        .clamp(1, 1000);
    let offset = q
        .get("offset")
        .and_then(|o| o.parse::<usize>().ok())
        .unwrap_or(0);
    let genre = q.get("genre").map(|s| s.as_str());
    let decade = q.get("decade").and_then(|d| d.parse::<u32>().ok());
    let query = q.get("q").map(|s| s.as_str());
    let (total, mut items) = s.library.tracks_page(genre, decade, query, limit, offset);
    for t in &mut items {
        t.lyrics = None;
    }
    Json(serde_json::json!({ "total": total, "items": items }))
}

/// `GET /api/library/tracks/{id}` — full track, extended credits and embedded lyrics included (#73).
async fn get_track(State(s): State<AppState>, Path(id): Path<String>) -> ApiResult<Json<Track>> {
    let t = s
        .library
        .track(&id)
        .ok_or_else(|| AurisError::TrackNotFound(id.clone()))?;
    Ok(Json(t))
}

/// `GET /api/library/facets` — genre/decade facets for the Nova-style home.
async fn get_facets(State(s): State<AppState>) -> Json<serde_json::Value> {
    let genres: Vec<serde_json::Value> = s
        .library
        .genres()
        .into_iter()
        .map(|g| {
            serde_json::json!({
                "name": g.name,
                "track_count": g.track_count,
                "album_count": g.album_count,
                "cover_url": cover_url(&s, g.cover_track_id.as_ref()),
            })
        })
        .collect();
    let decades: Vec<serde_json::Value> = s
        .library
        .decades()
        .into_iter()
        .map(|d| {
            serde_json::json!({
                "decade": d.decade,
                "track_count": d.track_count,
                "album_count": d.album_count,
                "cover_url": cover_url(&s, d.cover_track_id.as_ref()),
            })
        })
        .collect();
    Json(serde_json::json!({ "genres": genres, "decades": decades }))
}

/// `GET /api/library/stats` — global index counters (Volumio `collectionstats` equivalent, #74).
async fn get_library_stats(State(s): State<AppState>) -> Json<LibraryStats> {
    Json(s.library.stats())
}

/// `GET /api/library/loudness/{id}` — integrated loudness (LUFS) in cache for a
/// track (null if not measured) — #37.
async fn get_loudness(
    State(s): State<AppState>,
    Path(id): Path<String>,
) -> Json<serde_json::Value> {
    Json(serde_json::json!({
        "track_id": id,
        "lufs": s.library.loudness_get(&id),
        "cached_count": s.library.loudness_count(),
    }))
}

/// `POST /api/library/loudness/scan` — starts the R128 analysis of the whole
/// library in the background (full decode of local files) and
/// caches the LUFS of each track. Returns the counters immediately.
async fn post_loudness_scan(State(s): State<AppState>) -> ApiResult<Json<serde_json::Value>> {
    let lib = s.library.clone();
    let sources = s.sources.clone();
    std::thread::spawn(move || {
        let tracks = lib.tracks();
        let mut ok = 0usize;
        let mut failed = 0usize;
        for t in &tracks {
            let Some(path) = sources.local_path_for_uri(&t.uri) else {
                failed += 1;
                continue;
            };
            // a file that makes the decoder panic is one that failed (#1129)
            match contain(|| auris_player::loudness::analyze_file(&path)) {
                Ok(Ok(lufs)) if lufs.is_finite() => {
                    if lib.loudness_set(&t.id, lufs).is_ok() {
                        ok += 1;
                    } else {
                        failed += 1;
                    }
                }
                _ => failed += 1,
            }
        }
        tracing::info!("loudness scan terminé: {ok} pistes analysées, {failed} sans mesure");
    });
    Ok(Json(serde_json::json!({
        "started": true,
        "total": s.library.track_count(),
        "cached": s.library.loudness_count(),
    })))
}

async fn get_albums(State(s): State<AppState>) -> Json<serde_json::Value> {
    let albums = s.library.albums();
    let with_covers: Vec<serde_json::Value> = albums
        .into_iter()
        .map(|a| {
            let mut v = serde_json::to_value(&a).unwrap_or_default();
            if let Some(u) = cover_url(&s, a.cover_track_id.as_ref()) {
                v["cover_url"] = serde_json::Value::String(u);
            }
            v
        })
        .collect();
    Json(serde_json::Value::Array(with_covers))
}
async fn get_album(
    State(s): State<AppState>,
    Path(id): Path<String>,
) -> ApiResult<Json<serde_json::Value>> {
    let (album, tracks) = s
        .library
        .album(&id)
        .ok_or_else(|| AurisError::AlbumNotFound(id.clone()))?;
    Ok(Json(serde_json::json!({
        "album": album,
        "tracks": tracks,
        "cover_url": cover_url(&s, album.cover_track_id.as_ref()),
    })))
}
async fn get_artists(State(s): State<AppState>) -> Json<Vec<auris_core::Artist>> {
    Json(s.library.artists())
}
async fn get_artist(
    State(s): State<AppState>,
    Path(id): Path<String>,
) -> ApiResult<Json<serde_json::Value>> {
    let (artist, albums) = s
        .library
        .artist(&id)
        .ok_or_else(|| AurisError::ArtistNotFound(id.clone()))?;
    let tracks = s.library.artist_tracks(&id).unwrap_or_default();
    // Enrichments for the artist page: genres, year range, total duration, cached bio.
    let mut genres: Vec<String> = tracks
        .iter()
        .filter_map(|t| t.genre.clone())
        .flat_map(|g| {
            g.split(';')
                .map(|s| s.trim().to_string())
                .collect::<Vec<_>>()
        })
        .filter(|g| !g.is_empty())
        .collect();
    genres.sort();
    genres.dedup();
    let years: Vec<u32> = tracks.iter().filter_map(|t| t.year).collect();
    let duration_secs: f64 = tracks.iter().filter_map(|t| t.duration_secs).sum();
    let bio = s.library.bio_get(&artist.name.to_lowercase());
    Ok(Json(serde_json::json!({
        "artist": artist,
        "albums": albums,
        "tracks": tracks,
        "genres": genres,
        "year_min": years.iter().min().copied(),
        "year_max": years.iter().max().copied(),
        "duration_secs": duration_secs,
        "bio": bio,
        "cover_url": cover_url(&s, albums.iter().find_map(|a| a.cover_track_id.as_ref())),
    })))
}

/// `cover_url` for a `cover_track_id`, only when the cover is actually stored
/// (#372): clients probe `/api/library/cover/{id}` as soon as the URL is set,
/// so an unguarded URL means one 404 per cover in the browser console.
pub(crate) fn cover_url(s: &AppState, cover_track_id: Option<&String>) -> Option<String> {
    let id = cover_track_id?;
    s.library
        .has_cover_stored(id)
        .then(|| format!("/api/library/cover/{id}"))
}

async fn get_cover(State(s): State<AppState>, Path(track_id): Path<String>) -> Response {
    cover_response(&s, &track_id)
}

pub(crate) fn cover_response(s: &AppState, track_id: &str) -> Response {
    match s.library.cover(track_id) {
        Some(bytes) => (
            StatusCode::OK,
            [(header::CONTENT_TYPE, "image/jpeg")],
            bytes,
        )
            .into_response(),
        // No stored art: 204 instead of 404, no console noise for probing clients (#372).
        None => StatusCode::NO_CONTENT.into_response(),
    }
}

async fn post_scan(
    State(s): State<AppState>,
    Json(b): Json<ScanBody>,
) -> ApiResult<Json<serde_json::Value>> {
    match b.source_id {
        Some(id) => {
            if s.sources.get(&id).is_none() {
                return Err(ApiError(AurisError::SourceNotFound(id)));
            }
            s.library.scan_source(&id)?;
        }
        None => s.library.scan_all()?,
    }
    Ok(Json(
        serde_json::to_value(s.library.scan_status()).unwrap_or_default(),
    ))
}
async fn get_scan_status(State(s): State<AppState>) -> Json<serde_json::Value> {
    Json(serde_json::to_value(s.library.scan_status()).unwrap_or_default())
}
