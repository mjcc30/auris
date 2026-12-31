//! REST handlers of `/api/multiroom/*`.

use axum::{
    Json, Router,
    extract::{Path, State},
    response::IntoResponse,
    routing::{delete, get, post},
};

use super::sync::{Receive, apply_receive, broadcast};
use super::*;

/// `clock` and `receive` are called by another Auris: see `peer_auth`.
pub(crate) fn router() -> Router<AppState> {
    Router::new()
        .route("/api/multiroom/state", get(get_state))
        .route("/api/multiroom/clock", get(get_clock))
        .route("/api/multiroom/groups", post(post_group))
        .route("/api/multiroom/groups/{id}", delete(delete_group))
        .route("/api/multiroom/groups/{id}/members", post(post_member))
        .route("/api/multiroom/play", post(post_play))
        .route("/api/multiroom/pause", post(post_pause))
        .route("/api/multiroom/stop", post(post_stop))
        .route("/api/multiroom/seek", post(post_seek))
        .route("/api/multiroom/volume", post(post_volume))
        .route("/api/multiroom/receive", post(post_receive))
}

async fn get_state(State(s): State<AppState>) -> Json<MultiroomState> {
    Json(MultiroomState {
        self_id: s.multiroom.self_id.clone(),
        self_name: crate::dlna_renderer::friendly_name(&s),
        peers: s.multiroom.peers(),
        groups: s.multiroom.groups(),
        clocks: s.multiroom.clock_infos(),
    })
}

async fn get_clock(State(_s): State<AppState>) -> Json<serde_json::Value> {
    Json(serde_json::json!({ "now_ms": now_ms() }))
}

#[derive(Deserialize)]
struct GroupBody {
    name: String,
}

async fn post_group(State(s): State<AppState>, Json(b): Json<GroupBody>) -> Json<Group> {
    Json(s.multiroom.create_group(&b.name))
}

async fn delete_group(
    State(s): State<AppState>,
    Path(id): Path<String>,
) -> Json<serde_json::Value> {
    Json(serde_json::json!({ "removed": s.multiroom.delete_group(&id) }))
}

#[derive(Deserialize)]
struct MemberBody {
    member: String,
    #[serde(default = "default_true")]
    add: bool,
}

fn default_true() -> bool {
    true
}

async fn post_member(
    State(s): State<AppState>,
    Path(id): Path<String>,
    Json(b): Json<MemberBody>,
) -> axum::response::Response {
    match s.multiroom.set_member(&id, &b.member, b.add) {
        Some(g) => Json(g).into_response(),
        None => (
            axum::http::StatusCode::NOT_FOUND,
            Json(serde_json::json!({ "error": "groupe inconnu" })),
        )
            .into_response(),
    }
}

#[derive(Deserialize)]
struct PlayBody {
    group: String,
    #[serde(default)]
    uri: Option<String>,
    #[serde(default)]
    position: Option<f64>,
}

async fn post_play(State(s): State<AppState>, Json(b): Json<PlayBody>) -> axum::response::Response {
    // default uri = current track
    let uri = b.uri.or_else(|| s.engine.state().current.map(|t| t.uri));
    let position = b.position.unwrap_or_else(|| s.engine.state().position_secs);
    match broadcast(&s, &b.group, "play", uri, Some(position), None, None).await {
        Ok(rep) => Json(rep).into_response(),
        Err(e) => (
            axum::http::StatusCode::BAD_REQUEST,
            Json(serde_json::json!({ "error": e })),
        )
            .into_response(),
    }
}

#[derive(Deserialize)]
struct GroupBody2 {
    group: String,
}

async fn post_pause(
    State(s): State<AppState>,
    Json(b): Json<GroupBody2>,
) -> axum::response::Response {
    match broadcast(&s, &b.group, "pause", None, None, None, None).await {
        Ok(rep) => Json(rep).into_response(),
        Err(e) => (
            axum::http::StatusCode::BAD_REQUEST,
            Json(serde_json::json!({ "error": e })),
        )
            .into_response(),
    }
}

async fn post_stop(
    State(s): State<AppState>,
    Json(b): Json<GroupBody2>,
) -> axum::response::Response {
    match broadcast(&s, &b.group, "stop", None, None, None, None).await {
        Ok(rep) => Json(rep).into_response(),
        Err(e) => (
            axum::http::StatusCode::BAD_REQUEST,
            Json(serde_json::json!({ "error": e })),
        )
            .into_response(),
    }
}

#[derive(Deserialize)]
struct SeekBody {
    group: String,
    secs: f64,
}

async fn post_seek(State(s): State<AppState>, Json(b): Json<SeekBody>) -> axum::response::Response {
    match broadcast(&s, &b.group, "seek", None, Some(b.secs), None, None).await {
        Ok(rep) => Json(rep).into_response(),
        Err(e) => (
            axum::http::StatusCode::BAD_REQUEST,
            Json(serde_json::json!({ "error": e })),
        )
            .into_response(),
    }
}

#[derive(Deserialize)]
struct VolumeBody {
    group: String,
    /// targeted member (per-zone volume); absent = the whole group
    #[serde(default)]
    member: Option<String>,
    volume: u8,
}

async fn post_volume(
    State(s): State<AppState>,
    Json(b): Json<VolumeBody>,
) -> axum::response::Response {
    match broadcast(
        &s,
        &b.group,
        "volume",
        None,
        None,
        Some(b.volume),
        b.member.as_deref(),
    )
    .await
    {
        Ok(rep) => Json(rep).into_response(),
        Err(e) => (
            axum::http::StatusCode::BAD_REQUEST,
            Json(serde_json::json!({ "error": e })),
        )
            .into_response(),
    }
}

async fn post_receive(
    State(s): State<AppState>,
    Json(r): Json<Receive>,
) -> axum::response::Response {
    apply_receive(&s, r);
    Json(serde_json::json!({ "ok": true })).into_response()
}
