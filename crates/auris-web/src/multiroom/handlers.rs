//! REST handlers of `/api/multiroom/*`.

use axum::{
    Json,
    extract::{Path, State},
    response::IntoResponse,
};

use super::sync::{Receive, apply_receive, broadcast};
use super::*;

pub async fn get_state(State(s): State<AppState>) -> Json<MultiroomState> {
    Json(MultiroomState {
        self_id: s.multiroom.self_id.clone(),
        self_name: crate::dlna_renderer::friendly_name(&s),
        peers: s.multiroom.peers(),
        groups: s.multiroom.groups(),
        clocks: s.multiroom.clock_infos(),
    })
}

pub async fn get_clock(State(_s): State<AppState>) -> Json<serde_json::Value> {
    Json(serde_json::json!({ "now_ms": now_ms() }))
}

#[derive(Deserialize)]
pub struct GroupBody {
    name: String,
}

pub async fn post_group(State(s): State<AppState>, Json(b): Json<GroupBody>) -> Json<Group> {
    Json(s.multiroom.create_group(&b.name))
}

pub async fn delete_group(
    State(s): State<AppState>,
    Path(id): Path<String>,
) -> Json<serde_json::Value> {
    Json(serde_json::json!({ "removed": s.multiroom.delete_group(&id) }))
}

#[derive(Deserialize)]
pub struct MemberBody {
    member: String,
    #[serde(default = "default_true")]
    add: bool,
}

fn default_true() -> bool {
    true
}

pub async fn post_member(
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
pub struct PlayBody {
    group: String,
    #[serde(default)]
    uri: Option<String>,
    #[serde(default)]
    position: Option<f64>,
}

pub async fn post_play(
    State(s): State<AppState>,
    Json(b): Json<PlayBody>,
) -> axum::response::Response {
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
pub struct GroupBody2 {
    group: String,
}

pub async fn post_pause(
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

pub async fn post_stop(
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
pub struct SeekBody {
    group: String,
    secs: f64,
}

pub async fn post_seek(
    State(s): State<AppState>,
    Json(b): Json<SeekBody>,
) -> axum::response::Response {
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
pub struct VolumeBody {
    group: String,
    /// targeted member (per-zone volume); absent = the whole group
    #[serde(default)]
    member: Option<String>,
    volume: u8,
}

pub async fn post_volume(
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

pub async fn post_receive(
    State(s): State<AppState>,
    Json(r): Json<Receive>,
) -> axum::response::Response {
    apply_receive(&s, r);
    Json(serde_json::json!({ "ok": true })).into_response()
}
