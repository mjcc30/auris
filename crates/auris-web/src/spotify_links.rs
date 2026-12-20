//! Spotify links (#582): `POST /api/spotify/resolve` reads a Spotify link and
//! returns queue tracks. Library copies are used as is; the other tracks keep
//! a `spotify:track:<id>` URI that the sources resolve when it is played.
//! #832: `GET /api/spotify/candidates` lists the copies found for a track,
//! `PUT`/`DELETE /api/spotify/match` keep or forget the one the user chose.

use axum::{
    Json, Router,
    extract::{Query, State},
    routing::{get, post, put},
};
use serde::{Deserialize, Serialize};

use auris_core::{AurisError, MatchCandidate, MatchChoice, Track};
use auris_sources::{spotify_link, spotify_match};

use crate::{ApiResult, AppState, offload_io};

#[derive(Deserialize)]
struct ResolveBody {
    url: String,
}

#[derive(Serialize)]
struct LinkTracks {
    kind: spotify_link::LinkKind,
    name: String,
    tracks: Vec<Track>,
}

async fn post_resolve(
    State(s): State<AppState>,
    Json(b): Json<ResolveBody>,
) -> ApiResult<Json<LinkTracks>> {
    let link = spotify_link::parse_link(&b.url)
        .ok_or_else(|| AurisError::InvalidUri(format!("lien Spotify non reconnu : {}", b.url)))?;
    let entity = offload_io(move || spotify_link::fetch(&link)).await?;
    let tracks = spotify_match::queue_tracks(&entity, |q| s.library.search(q));
    Ok(Json(LinkTracks {
        kind: entity.kind,
        name: entity.name,
        tracks,
    }))
}

#[derive(Deserialize)]
struct TrackQuery {
    uri: String,
}

async fn get_candidates(
    State(s): State<AppState>,
    Query(q): Query<TrackQuery>,
) -> ApiResult<Json<Vec<MatchCandidate>>> {
    Ok(Json(spotify_match::candidates(&s.sources, &q.uri).await?))
}

async fn put_match(
    State(s): State<AppState>,
    Json(b): Json<MatchChoice>,
) -> ApiResult<Json<MatchChoice>> {
    spotify_match::remember_choice(&s.sources, &b.uri, &b.chosen)?;
    Ok(Json(MatchChoice {
        uri: b.uri,
        chosen: b.chosen.trim().to_string(),
    }))
}

async fn delete_match(
    State(s): State<AppState>,
    Query(q): Query<TrackQuery>,
) -> ApiResult<Json<serde_json::Value>> {
    let removed = spotify_match::forget_choice(&s.sources, &q.uri)?;
    Ok(Json(serde_json::json!({ "removed": removed })))
}

pub(crate) fn router() -> Router<AppState> {
    Router::new()
        .route("/api/spotify/resolve", post(post_resolve))
        .route("/api/spotify/candidates", get(get_candidates))
        .route("/api/spotify/match", put(put_match).delete(delete_match))
}
