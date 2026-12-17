//! Spotify links (#582): `POST /api/spotify/resolve` reads a Spotify link and
//! returns queue tracks. Library copies are used as is; the other tracks keep
//! a `spotify:track:<id>` URI that the sources resolve when it is played.

use axum::{Json, Router, extract::State, routing::post};
use serde::{Deserialize, Serialize};

use auris_core::{AurisError, Track};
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

pub(crate) fn router() -> Router<AppState> {
    Router::new().route("/api/spotify/resolve", post(post_resolve))
}
