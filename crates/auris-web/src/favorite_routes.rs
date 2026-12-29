//! What the listener keeps and plays: favorites, pins, history, listen statistics.

use axum::{
    Json, Router,
    extract::{Query, State},
    routing::{get, post},
};
use serde::Deserialize;

use auris_core::{AurisError, FavKind, Favorites, PinKind, Pins, Track};

use crate::{ApiResult, AppState, library_routes::cover_url};

pub(crate) fn router() -> Router<AppState> {
    Router::new()
        .route("/api/library/history", get(get_history))
        .route("/api/favorites", get(get_favorites))
        .route("/api/favorites/toggle", post(post_favorite_toggle))
        .route("/api/favorites/resolved", get(get_favorites_resolved))
        .route("/api/pins", get(get_pins))
        .route("/api/pins/toggle", post(post_pin_toggle))
        .route("/api/pins/resolved", get(get_pins_resolved))
        .route("/api/listens/stats", get(get_listen_stats))
}

/// `GET /api/library/history?limit=50` — recently played tracks (most recent first),
/// each with `last_played` (Unix timestamp) — #69.
async fn get_history(
    State(s): State<AppState>,
    Query(q): Query<std::collections::HashMap<String, String>>,
) -> Json<Vec<serde_json::Value>> {
    let limit = q
        .get("limit")
        .and_then(|l| l.parse::<usize>().ok())
        .unwrap_or(50)
        .clamp(1, 500);
    let out = s
        .library
        .history_tracks(limit)
        .into_iter()
        .map(|(t, played_at)| {
            let mut v = serde_json::to_value(&t).unwrap_or_default();
            if let Some(m) = v.as_object_mut() {
                m.insert("last_played".into(), played_at.into());
            }
            v
        })
        .collect();
    Json(out)
}

/// `GET /api/favorites` — favorite IDs (tracks / albums / artists).
async fn get_favorites(State(s): State<AppState>) -> Json<Favorites> {
    Json(s.library.favorites())
}

#[derive(Deserialize)]
struct FavToggleBody {
    kind: FavKind,
    id: String,
}

/// `POST /api/favorites/toggle` — toggles a favorite, returns the new state.
async fn post_favorite_toggle(
    State(s): State<AppState>,
    Json(b): Json<FavToggleBody>,
) -> ApiResult<Json<serde_json::Value>> {
    let favorited = s.library.toggle_favorite(b.kind, &b.id)?;
    Ok(Json(serde_json::json!({
        "kind": b.kind,
        "id": b.id,
        "favorited": favorited,
    })))
}

/// `GET /api/favorites/resolved` — favorites resolved to full objects (for the Favorites view).
async fn get_favorites_resolved(State(s): State<AppState>) -> Json<serde_json::Value> {
    let tracks = s.library.favorite_tracks();
    let albums: Vec<serde_json::Value> = s
        .library
        .favorite_albums()
        .into_iter()
        .map(|a| {
            let mut v = serde_json::to_value(&a).unwrap_or_default();
            if let Some(u) = cover_url(&s, a.cover_track_id.as_ref()) {
                v["cover_url"] = serde_json::Value::String(u);
            }
            v
        })
        .collect();
    let artists = s.library.favorite_artists();
    Json(serde_json::json!({
        "tracks": tracks,
        "albums": albums,
        "artists": artists,
    }))
}

/// `GET /api/pins` — pinned IDs (albums / playlists / radios), #70.
async fn get_pins(State(s): State<AppState>) -> Json<Pins> {
    Json(s.library.pins())
}

#[derive(Deserialize)]
struct PinToggleBody {
    kind: PinKind,
    id: String,
}

/// `POST /api/pins/toggle` — toggles a pin, returns the new state.
async fn post_pin_toggle(
    State(s): State<AppState>,
    Json(body): Json<PinToggleBody>,
) -> ApiResult<Json<serde_json::Value>> {
    if body.id.trim().is_empty() {
        return Err(AurisError::other("id vide".to_string()).into());
    }
    let on = s.library.toggle_pin(body.kind, &body.id)?;
    Ok(Json(serde_json::json!({
        "kind": body.kind,
        "id": body.id,
        "pinned": on,
    })))
}

/// `GET /api/pins/resolved` — resolved pins: albums (with cover_url) and full
/// playlists, radios as raw IDs/URLs (resolved client-side in the radio list).
async fn get_pins_resolved(State(s): State<AppState>) -> Json<serde_json::Value> {
    let albums: Vec<serde_json::Value> = s
        .library
        .pinned_albums()
        .into_iter()
        .map(|a| {
            let mut v = serde_json::to_value(&a).unwrap_or_default();
            if let Some(u) = cover_url(&s, a.cover_track_id.as_ref()) {
                v["cover_url"] = serde_json::Value::String(u);
            }
            v
        })
        .collect();
    let playlists = s.library.pinned_playlists();
    let radios = s.library.pins().radios;
    Json(serde_json::json!({
        "albums": albums,
        "playlists": playlists,
        "radios": radios,
    }))
}

/// `GET /api/listens/stats?period=7d|30d|365d|all&limit=10` — top listens
/// (tracks / artists / albums) computed from the playback history (#108).
async fn get_listen_stats(
    State(s): State<AppState>,
    Query(q): Query<std::collections::HashMap<String, String>>,
) -> Json<serde_json::Value> {
    let span_secs: Option<i64> = match q.get("period").map(|p| p.as_str()).unwrap_or("30d") {
        "7d" => Some(7 * 86_400),
        "30d" => Some(30 * 86_400),
        "365d" => Some(365 * 86_400),
        _ => None, // "all"
    };
    let limit = q
        .get("limit")
        .and_then(|l| l.parse::<usize>().ok())
        .unwrap_or(10)
        .clamp(1, 50);
    let cutoff = span_secs.map(|sp| chrono::Utc::now().timestamp() - sp);
    let hist = s.library.history_tracks(1000);

    let mut track_counts: std::collections::BTreeMap<String, (usize, &Track)> =
        std::collections::BTreeMap::new();
    let mut artist_counts: std::collections::BTreeMap<String, usize> =
        std::collections::BTreeMap::new();
    let mut album_counts: std::collections::BTreeMap<(String, String), usize> =
        std::collections::BTreeMap::new();
    for (t, at) in &hist {
        if let Some(c) = cutoff
            && *at < c
        {
            continue;
        }
        track_counts
            .entry(t.id.clone())
            .and_modify(|(n, _)| *n += 1)
            .or_insert((1, t));
        if !t.artist.is_empty() {
            *artist_counts.entry(t.artist.clone()).or_insert(0) += 1;
        }
        if !t.album.is_empty() {
            *album_counts
                .entry((t.album.clone(), t.artist.clone()))
                .or_insert(0) += 1;
        }
    }

    let mut top_tracks: Vec<serde_json::Value> = {
        let mut v: Vec<_> = track_counts.into_iter().collect();
        v.sort_by_key(|(_, (n, _))| std::cmp::Reverse(*n));
        v.into_iter()
            .take(limit)
            .map(|(id, (count, t))| {
                let mut m = serde_json::to_value(t).unwrap_or_default();
                if let Some(o) = m.as_object_mut() {
                    o.insert("count".into(), count.into());
                    o.insert("id".into(), id.into());
                }
                m
            })
            .collect()
    };
    let _ = &mut top_tracks;
    let top_artists: Vec<serde_json::Value> = {
        let mut v: Vec<_> = artist_counts.into_iter().collect();
        v.sort_by_key(|(_, n)| std::cmp::Reverse(*n));
        v.into_iter()
            .take(limit)
            .map(|(name, count)| serde_json::json!({ "name": name, "count": count }))
            .collect()
    };
    let top_albums: Vec<serde_json::Value> = {
        let mut v: Vec<_> = album_counts.into_iter().collect();
        v.sort_by_key(|(_, n)| std::cmp::Reverse(*n));
        v.into_iter()
            .take(limit)
            .map(|((title, artist), count)| {
                serde_json::json!({ "title": title, "artist": artist, "count": count })
            })
            .collect()
    };

    Json(serde_json::json!({
        "period": q.get("period").cloned().unwrap_or_else(|| "30d".into()),
        "total": hist.len(),
        "top_tracks": top_tracks,
        "top_artists": top_artists,
        "top_albums": top_albums,
    }))
}
