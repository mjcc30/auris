//! Player and queue routes: transport, volume, repeat, shuffle, queue edits.

use axum::{
    Json, Router,
    extract::{Path, State},
    routing::{delete, get, post},
};
use serde::Deserialize;

use auris_core::{RepeatMode, Track};

use crate::{
    ApiError, ApiResult, AppState, flow, list_body, live,
    play::{self, resolve_uri_tracks},
    state_feed,
};

pub(crate) fn router() -> Router<AppState> {
    Router::new()
        // player
        .route("/api/state", get(state_feed::get_state))
        .route("/api/player/play", list_body::route(post(play::post_play)))
        .route(
            "/api/player/pause",
            post(|State(s): State<AppState>| async move {
                s.engine.pause();
                Json(s.engine.state())
            }),
        )
        .route(
            "/api/player/resume",
            post(|State(s): State<AppState>| async move {
                s.engine.resume();
                Json(s.engine.state())
            }),
        )
        .route(
            "/api/player/stop",
            post(|State(s): State<AppState>| async move {
                s.engine.stop();
                Json(s.engine.state())
            }),
        )
        .route(
            "/api/player/next",
            post(|State(s): State<AppState>| async move {
                // Flow #120: a manual "next" before 90% of the track = penalized skip.
                flow::record_manual_skip(&s);
                s.engine.next();
                Json(s.engine.state())
            }),
        )
        .route(
            "/api/player/prev",
            post(|State(s): State<AppState>| async move {
                s.engine.prev();
                Json(s.engine.state())
            }),
        )
        .route("/api/player/seek", post(post_seek))
        .route("/api/player/volume", post(post_volume))
        .route("/api/player/mute", post(post_mute))
        .route("/api/player/repeat", post(post_repeat))
        .route("/api/player/shuffle", post(post_shuffle))
        .route("/api/player/output", post(live::post_output))
        .route("/api/player/clients", get(live::get_clients))
        // queue
        .route("/api/queue", get(get_queue).post(post_queue))
        .route("/api/queue/add", post(play::post_queue_add))
        .route("/api/queue/add-next", post(play::post_queue_add_next))
        .route(
            "/api/queue/append",
            list_body::route(post(post_queue_append)),
        )
        .route("/api/queue/move", post(post_queue_move))
        .route(
            "/api/queue/clear",
            post(|State(s): State<AppState>| async move {
                s.engine.clear_queue();
                Json(s.engine.state())
            }),
        )
        .route("/api/queue/{index}", delete(delete_queue_item))
}

#[derive(Deserialize)]
struct SeekBody {
    secs: f64,
}

#[derive(Deserialize)]
struct VolumeBody {
    volume: u8,
}

#[derive(Deserialize)]
struct MuteBody {
    muted: bool,
}

#[derive(Deserialize)]
struct RepeatBody {
    mode: RepeatMode,
}

#[derive(Deserialize)]
struct ShuffleBody {
    enabled: bool,
}

/// Reorder the queue (#432): move the item at `from` to position `to`.
#[derive(Deserialize)]
struct QueueMoveBody {
    from: usize,
    to: usize,
}

async fn post_seek(
    State(s): State<AppState>,
    Json(b): Json<SeekBody>,
) -> Json<auris_core::PlayerState> {
    s.engine.seek(b.secs);
    Json(s.engine.state())
}
async fn post_volume(
    State(s): State<AppState>,
    Json(b): Json<VolumeBody>,
) -> Json<auris_core::PlayerState> {
    s.engine.set_volume(b.volume);
    Json(s.engine.state())
}
async fn post_mute(
    State(s): State<AppState>,
    Json(b): Json<MuteBody>,
) -> Json<auris_core::PlayerState> {
    s.engine.set_muted(b.muted);
    Json(s.engine.state())
}
async fn post_repeat(
    State(s): State<AppState>,
    Json(b): Json<RepeatBody>,
) -> Json<auris_core::PlayerState> {
    s.engine.set_repeat(b.mode);
    Json(s.engine.state())
}
async fn post_shuffle(
    State(s): State<AppState>,
    Json(b): Json<ShuffleBody>,
) -> Json<auris_core::PlayerState> {
    s.engine.set_shuffle(b.enabled);
    Json(s.engine.state())
}

async fn get_queue(State(s): State<AppState>) -> Json<auris_core::Queue> {
    Json(s.engine.state().queue)
}
async fn post_queue(
    State(s): State<AppState>,
    Json(t): Json<Track>,
) -> ApiResult<Json<auris_core::PlayerState>> {
    s.engine.enqueue(t);
    Ok(Json(s.engine.state()))
}

#[derive(Deserialize)]
struct QueueAppendBody {
    uris: Vec<String>,
    /// Display titles aligned with `uris` (#145); absent = fallback to the URI.
    #[serde(default)]
    titles: Vec<Option<String>>,
}

/// Adds several URIs at the end of the queue in one call (#106 auto "play next":
/// the auto mix feeds the queue without N requests). Each URI is resolved like
/// `POST /api/queue/add` (folder -> recursive, file -> track, upsert
/// library if out of scan).
async fn post_queue_append(
    State(s): State<AppState>,
    Json(b): Json<QueueAppendBody>,
) -> ApiResult<Json<serde_json::Value>> {
    let mut tracks = Vec::new();
    let mut failed = None;
    for (i, uri) in b.uris.iter().enumerate() {
        if uri.trim().is_empty() {
            continue;
        }
        let title = b.titles.get(i).cloned().flatten();
        match resolve_uri_tracks(&s, uri, &title).await {
            Ok(found) => tracks.extend(found),
            Err(e) => {
                failed = Some(e);
                break;
            }
        }
    }
    let added = tracks.len();
    // one edit for all; what was found before a failure is still added
    s.engine.enqueue_all(tracks);
    if let Some(e) = failed {
        return Err(e);
    }
    Ok(Json(serde_json::json!({
        "added": added,
        "state": s.engine.state(),
    })))
}

async fn delete_queue_item(
    State(s): State<AppState>,
    Path(i): Path<usize>,
) -> Json<auris_core::PlayerState> {
    s.engine.remove_queue_item(i);
    Json(s.engine.state())
}

async fn post_queue_move(
    State(s): State<AppState>,
    Json(b): Json<QueueMoveBody>,
) -> ApiResult<Json<auris_core::PlayerState>> {
    let len = s.engine.state().queue.len();
    if b.from >= len || b.to >= len {
        return Err(ApiError(auris_core::AurisError::other(format!(
            "queue move: index hors limites (file de {len} titres)"
        ))));
    }
    s.engine.move_queue_item(b.from, b.to);
    Ok(Json(s.engine.state()))
}
