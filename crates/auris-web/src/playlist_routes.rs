//! Playlist routes: list, create, edit, delete, play, add.

use axum::{
    Json, Router,
    extract::{Path, State},
    routing::{get, post},
};
use serde::{Deserialize, Deserializer};

use auris_core::{AurisError, Playlist, SmartRules};

use crate::{
    ApiError, ApiResult, AppState,
    play::{QueueAddBody, resolve_uri_tracks},
};

pub(crate) fn router() -> Router<AppState> {
    Router::new()
        .route("/api/playlists", get(get_playlists).post(post_playlist))
        .route(
            "/api/playlists/{id}",
            get(get_playlist)
                .delete(delete_playlist)
                .patch(patch_playlist),
        )
        .route("/api/playlists/{id}/play", post(post_playlist_play))
        .route("/api/playlists/{id}/add", post(post_playlist_add))
}

#[derive(Deserialize)]
struct PlaylistBody {
    name: String,
    /// If absent: the current queue is saved.
    track_ids: Option<Vec<String>>,
    /// If set: the playlist is created from this URI (file or
    /// folder, browsed recursively) — used from Browse.
    uri: Option<String>,
    /// If set: smart playlist (#98) — the list is evaluated dynamically
    /// against the library on each playback.
    rules: Option<SmartRules>,
}

#[derive(Deserialize)]
struct PlaylistPatchBody {
    name: Option<String>,
    /// `Some(Some(r))` = rules, `Some(None)` = back to static, absent = unchanged.
    #[serde(default, deserialize_with = "null_is_given")]
    rules: Option<Option<SmartRules>>,
    /// Reordering (#106): new track order (static list only).
    track_ids: Option<Vec<String>>,
}

/// Reads `null` as `Some(None)`: serde alone reads it as `None`, like an
/// absent field (#1110).
fn null_is_given<'de, D: Deserializer<'de>>(d: D) -> Result<Option<Option<SmartRules>>, D::Error> {
    Option::deserialize(d).map(Some)
}

async fn get_playlists(State(s): State<AppState>) -> Json<Vec<serde_json::Value>> {
    // Enriched with `track_count`: for a smart playlist (#98), the count is
    // the dynamically evaluated one (otherwise `track_ids.len()`).
    let mut out = Vec::new();
    for p in s.library.playlists() {
        let mut v = serde_json::to_value(&p).unwrap_or_default();
        if let Some(obj) = v.as_object_mut() {
            let n = match &p.rules {
                Some(r) => s.library.eval_smart(r).len(),
                None => p.track_ids.len(),
            };
            obj.insert("track_count".into(), n.into());
        }
        out.push(v);
    }
    Json(out)
}

async fn post_playlist(
    State(s): State<AppState>,
    Json(b): Json<PlaylistBody>,
) -> ApiResult<Json<Playlist>> {
    if let Some(rules) = b.rules {
        let p = s.library.create_smart_playlist(&b.name, rules)?;
        return Ok(Json(p));
    }
    let ids = if let Some(uri) = b.uri {
        // creation from Browse: file or folder (recursive)
        resolve_uri_tracks(&s, &uri, &None)
            .await?
            .iter()
            .map(|t| t.id.clone())
            .collect()
    } else if let Some(ids) = b.track_ids {
        ids
    } else {
        // saving the queue: out-of-scan tracks are indexed there
        let queue = s.engine.state().queue;
        for t in queue.iter() {
            s.library.upsert_track(t)?;
        }
        queue.iter().map(|t| t.id.clone()).collect()
    };
    let p = s.library.create_playlist(&b.name, ids)?;
    Ok(Json(p))
}

async fn get_playlist(
    State(s): State<AppState>,
    Path(id): Path<String>,
) -> ApiResult<Json<serde_json::Value>> {
    let (p, tracks) = s
        .library
        .playlist(&id)
        .ok_or_else(|| AurisError::other(format!("playlist introuvable: {id}")))?;
    Ok(Json(serde_json::json!({ "playlist": p, "tracks": tracks })))
}

async fn delete_playlist(
    State(s): State<AppState>,
    Path(id): Path<String>,
) -> ApiResult<Json<serde_json::Value>> {
    if !s.library.delete_playlist(&id)? {
        return Err(AurisError::other(format!("playlist introuvable: {id}")).into());
    }
    Ok(Json(serde_json::json!({ "removed": id })))
}

/// `PATCH /api/playlists/{id}` — renames and/or replaces the rules of a smart
/// playlist (#98). `rules: null` switches the list back to static.
async fn patch_playlist(
    State(s): State<AppState>,
    Path(id): Path<String>,
    Json(b): Json<PlaylistPatchBody>,
) -> ApiResult<Json<Playlist>> {
    let p = s
        .library
        .update_playlist(&id, b.name.as_deref(), b.rules, b.track_ids)?
        .ok_or_else(|| AurisError::other(format!("playlist introuvable: {id}")))?;
    Ok(Json(p))
}

async fn post_playlist_play(
    State(s): State<AppState>,
    Path(id): Path<String>,
) -> ApiResult<Json<auris_core::PlayerState>> {
    let (_, tracks) = s
        .library
        .playlist(&id)
        .ok_or_else(|| AurisError::other(format!("playlist introuvable: {id}")))?;
    if tracks.is_empty() {
        return Err(AurisError::other("playlist vide".to_string()).into());
    }
    s.engine.play_queue(tracks, 0);
    Ok(Json(s.engine.state()))
}

/// Adds a URI (file or folder, played recursively) to a playlist.
async fn post_playlist_add(
    State(s): State<AppState>,
    Path(id): Path<String>,
    Json(b): Json<QueueAddBody>,
) -> ApiResult<Json<serde_json::Value>> {
    // Resolves the uri into tracks: folder -> all its audio files (recursive),
    // file -> the track (created/recorded if out of scan).
    let tracks = resolve_uri_tracks(&s, &b.uri, &b.title).await?;
    let ids = tracks.iter().map(|t| t.id.clone()).collect::<Vec<_>>();
    let p = s
        .library
        .add_to_playlist(&id, ids.clone())
        .map_err(ApiError)?
        .ok_or_else(|| AurisError::other(format!("playlist introuvable: {id}")))?;
    Ok(Json(serde_json::json!({
        "playlist": p,
        "added": ids.len(),
    })))
}
