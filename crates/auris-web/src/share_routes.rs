//! Share links: the owner's routes, and the public page and streams they lead to.

use axum::{
    Json, Router,
    extract::{Path, State},
    http::{StatusCode, header},
    response::{IntoResponse, Response},
    routing::{delete, get},
};
use serde::Deserialize;

use auris_core::{AurisError, ShareKind, ShareLink, Track};

use crate::{
    ApiError, ApiResult, AppState, audio_content_type, file_stream, library_routes::cover_response,
    page_routes::html_response, util::html_escape,
};

/// Create, list and revoke links: behind the access token.
pub(crate) fn protected_router() -> Router<AppState> {
    Router::new()
        .route("/api/shares", get(get_shares).post(post_share))
        .route("/api/shares/{token}", delete(delete_share))
}

/// What a link opens: answers anyone, the share token in the URL is the key (#97).
pub(crate) fn public_router() -> Router<AppState> {
    Router::new()
        .route("/api/public/shares/{token}", get(public_share))
        .route("/share/{token}", get(share_page))
        .route("/share/{token}/stream", get(share_stream))
        .route("/share/{token}/stream/{track_id}", get(share_stream_track))
        .route("/share/{token}/cover/{track_id}", get(share_cover))
}

#[derive(Deserialize)]
struct ShareBody {
    kind: ShareKind,
    /// ID of the resource (track / album / playlist).
    id: String,
    /// Seconds before expiration; absent = permanent.
    expires_in_secs: Option<i64>,
}

fn share_json(s: &ShareLink) -> serde_json::Value {
    let mut v = serde_json::to_value(s).unwrap_or_default();
    v["url"] = serde_json::json!(format!("/share/{}", s.token));
    v
}

fn share_not_found(token: &str) -> Response {
    (
        StatusCode::NOT_FOUND,
        Json(serde_json::json!({ "error": format!("lien de partage introuvable ou expire: {token}") })),
    )
        .into_response()
}

async fn get_shares(State(s): State<AppState>) -> Json<Vec<serde_json::Value>> {
    Json(s.library.shares().iter().map(share_json).collect())
}

async fn post_share(
    State(s): State<AppState>,
    Json(b): Json<ShareBody>,
) -> ApiResult<(StatusCode, Json<serde_json::Value>)> {
    // the resource must exist; its title is frozen in the link
    let title = match b.kind {
        ShareKind::Track => {
            s.library
                .track(&b.id)
                .ok_or_else(|| AurisError::TrackNotFound(b.id.clone()))?
                .title
        }
        ShareKind::Album => {
            s.library
                .album(&b.id)
                .ok_or_else(|| AurisError::AlbumNotFound(b.id.clone()))?
                .0
                .title
        }
        ShareKind::Playlist => {
            s.library
                .playlist(&b.id)
                .ok_or_else(|| AurisError::other(format!("playlist introuvable: {}", b.id)))?
                .0
                .name
        }
    };
    let share = s
        .library
        .create_share(b.kind, &b.id, &title, b.expires_in_secs)?;
    Ok((StatusCode::CREATED, Json(share_json(&share))))
}

async fn delete_share(State(s): State<AppState>, Path(token): Path<String>) -> Response {
    match s.library.delete_share(&token) {
        Ok(true) => (
            StatusCode::OK,
            Json(serde_json::json!({ "ok": true, "removed": token })),
        )
            .into_response(),
        Ok(false) => share_not_found(&token),
        Err(e) => ApiError(e).into_response(),
    }
}

/// Resolved tracks of a link (single track, album or playlist).
fn share_tracks(s: &AppState, share: &ShareLink) -> Result<Vec<Track>, AurisError> {
    match share.kind {
        ShareKind::Track => {
            Ok(vec![s.library.track(&share.id).ok_or_else(|| {
                AurisError::TrackNotFound(share.id.clone())
            })?])
        }
        ShareKind::Album => Ok(s
            .library
            .album(&share.id)
            .ok_or_else(|| AurisError::AlbumNotFound(share.id.clone()))?
            .1),
        ShareKind::Playlist => Ok(s
            .library
            .playlist(&share.id)
            .ok_or_else(|| AurisError::other(format!("playlist introuvable: {}", share.id)))?
            .1),
    }
}

/// The track of a link that has this id, `None` when the link does not share it.
fn shared_track(
    s: &AppState,
    share: &ShareLink,
    track_id: &str,
) -> Result<Option<Track>, AurisError> {
    let tracks = share_tracks(s, share)?;
    Ok(tracks.into_iter().find(|t| t.id == track_id))
}

fn not_in_share() -> Response {
    (
        StatusCode::NOT_FOUND,
        Json(serde_json::json!({ "error": "piste hors du partage" })),
    )
        .into_response()
}

/// Address of a stored cover under the link: the one of the library needs the
/// access token (#1111).
fn share_cover_url(s: &AppState, share: &ShareLink, track_id: &str) -> Option<String> {
    s.library
        .has_cover_stored(track_id)
        .then(|| format!("/share/{}/cover/{track_id}", share.token))
}

fn stream_url(share: &ShareLink, track_id: &str) -> String {
    match share.kind {
        ShareKind::Track => format!("/share/{}/stream", share.token),
        _ => format!("/share/{}/stream/{}", share.token, track_id),
    }
}

fn share_payload(s: &AppState, share: &ShareLink) -> Result<serde_json::Value, AurisError> {
    let tracks = share_tracks(s, share)?;
    let items: Vec<serde_json::Value> = tracks
        .iter()
        .map(|t| {
            serde_json::json!({
                "id": t.id,
                "title": t.title,
                "artist": t.artist,
                "album": t.album,
                "duration_secs": t.duration_secs,
                "cover_url": t.has_cover.then(|| share_cover_url(s, share, &t.id)).flatten(),
                "stream_url": stream_url(share, &t.id),
            })
        })
        .collect();
    Ok(serde_json::json!({
        "kind": share.kind,
        "title": share.title,
        "created_at": share.created_at,
        "expires_at": share.expires_at,
        "cover_url": tracks
            .iter()
            .find(|t| t.has_cover)
            .and_then(|t| share_cover_url(s, share, &t.id)),
        "tracks": items,
    }))
}

/// Public JSON of a share link (no authentication, like the HTML page).
async fn public_share(State(s): State<AppState>, Path(token): Path<String>) -> Response {
    let Some(share) = s.library.share(&token) else {
        return share_not_found(&token);
    };
    match share_payload(&s, &share) {
        Ok(v) => Json(v).into_response(),
        Err(e) => ApiError(e).into_response(),
    }
}

/// The whole file of a shared track: share links take no range.
async fn stream_response(s: &AppState, t: &Track) -> Response {
    let answer = async {
        let file = file_stream::open(s, t).await?;
        let len = file.len;
        let body = file.body(0, len).await?;
        Ok::<_, ApiError>((
            [(header::CONTENT_TYPE, audio_content_type(&t.uri))],
            len.map(|len| [(header::CONTENT_LENGTH, len.to_string())]),
            body,
        ))
    };
    answer.await.into_response()
}

/// Audio stream of a "track" link: `/share/<token>/stream`.
async fn share_stream(State(s): State<AppState>, Path(token): Path<String>) -> Response {
    let Some(share) = s.library.share(&token) else {
        return share_not_found(&token);
    };
    if share.kind != ShareKind::Track {
        return ApiError(AurisError::other(
            "ce lien ne partage pas une piste seule".to_string(),
        ))
        .into_response();
    }
    let Some(t) = s.library.track(&share.id) else {
        return share_not_found(&token);
    };
    stream_response(&s, &t).await
}

/// Audio stream of a track of an "album"/"playlist" link: `/share/<token>/stream/<track_id>`.
async fn share_stream_track(
    State(s): State<AppState>,
    Path((token, track_id)): Path<(String, String)>,
) -> Response {
    let Some(share) = s.library.share(&token) else {
        return share_not_found(&token);
    };
    // a "track" link is only served by /share/<token>/stream
    if share.kind == ShareKind::Track {
        return not_in_share();
    }
    match shared_track(&s, &share, &track_id) {
        Ok(Some(t)) => stream_response(&s, &t).await,
        Ok(None) => not_in_share(),
        Err(e) => ApiError(e).into_response(),
    }
}

/// Cover of a track of a link of any kind: `/share/<token>/cover/<track_id>`.
/// Never kept by a browser or a proxy: a copy would outlive a revoked link.
async fn share_cover(
    State(s): State<AppState>,
    Path((token, track_id)): Path<(String, String)>,
) -> Response {
    let Some(share) = s.library.share(&token) else {
        return share_not_found(&token);
    };
    match shared_track(&s, &share, &track_id) {
        Ok(Some(t)) => (
            [(header::CACHE_CONTROL, "no-store")],
            cover_response(&s, &t.id),
        )
            .into_response(),
        Ok(None) => not_in_share(),
        Err(e) => ApiError(e).into_response(),
    }
}

/// Nova-style public mini-page (dark, green accent) for a share link.
async fn share_page(State(s): State<AppState>, Path(token): Path<String>) -> Response {
    let Some(share) = s.library.share(&token) else {
        return share_not_found(&token);
    };
    let payload = match share_payload(&s, &share) {
        Ok(v) => v,
        Err(e) => return ApiError(e).into_response(),
    };
    let title = html_escape(&share.title);
    let kind_label = match share.kind {
        ShareKind::Track => "Piste",
        ShareKind::Album => "Album",
        ShareKind::Playlist => "Playlist",
    };
    let cover = payload["cover_url"]
        .as_str()
        .map(|c| format!("<img class=\"cover\" src=\"{}\" alt=\"\">", html_escape(c)))
        .unwrap_or_default();
    let player = if share.kind == ShareKind::Track {
        let src = format!("/share/{}/stream", share.token);
        format!("<audio controls preload=\"none\" src=\"{src}\"></audio>")
    } else {
        let items: String = payload["tracks"]
            .as_array()
            .map(|arr| {
                arr.iter()
                    .enumerate()
                    .map(|(i, t)| {
                        format!(
                            "<li><button data-src=\"{}\">{}. {} — {}</button></li>",
                            html_escape(t["stream_url"].as_str().unwrap_or("")),
                            i + 1,
                            html_escape(t["title"].as_str().unwrap_or("?")),
                            html_escape(t["artist"].as_str().unwrap_or("?")),
                        )
                    })
                    .collect::<Vec<_>>()
                    .join("")
            })
            .unwrap_or_default();
        format!(
            "<audio controls preload=\"none\" id=\"a\"></audio><ol class=\"tracks\">{items}</ol>
<script>var a=document.getElementById('a');document.querySelectorAll('.tracks button').forEach(function(b){{b.onclick=function(){{a.src=b.dataset.src;a.play();}};}});</script>"
        )
    };
    let html = format!(
        "<!doctype html><html lang=\"fr\"><head><meta charset=\"utf-8\"><meta name=\"viewport\" content=\"width=device-width, initial-scale=1\"><title>{title} — Auris</title><style>
body{{margin:0;min-height:100vh;display:flex;align-items:center;justify-content:center;background:#0a0a0a;color:#f5f5f5;font-family:-apple-system,'Segoe UI',Roboto,sans-serif}}
.card{{background:#161616;border:1px solid #262626;border-radius:16px;padding:32px;max-width:520px;width:92%;box-shadow:0 12px 40px rgba(0,0,0,.5)}}
.cover{{width:100%;border-radius:12px;margin-bottom:16px}}
h1{{font-size:22px;margin:0 0 4px}}
.kind{{color:#D4AF37;font-size:12px;text-transform:uppercase;letter-spacing:.12em;margin-bottom:16px}}
audio{{width:100%;margin:8px 0 16px}}
ol.tracks{{margin:0;padding-left:0;list-style:none;max-height:300px;overflow:auto}}
ol.tracks li{{margin:2px 0}}
ol.tracks button{{width:100%;text-align:left;background:#1f1f1f;color:#f5f5f5;border:1px solid #2a2a2a;border-radius:8px;padding:10px 12px;cursor:pointer;font-size:14px}}
ol.tracks button:hover{{border-color:#D4AF37}}
footer{{margin-top:16px;color:#888;font-size:12px;text-align:center}}
</style></head><body><main class=\"card\">{cover}<h1>{title}</h1><div class=\"kind\">{kind_label} partagée avec Auris</div>{player}<footer>Partagé depuis Auris — lecteur audiophile open source (AGPL-3.0)</footer></main></body></html>"
    );
    html_response(html.into_bytes())
}
