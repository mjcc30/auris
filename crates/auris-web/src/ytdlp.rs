//! Settings routes for the external `yt-dlp` binary (#200, YouTube source #87).
//! The logic lives in `auris_sources::ytdlp`, shared with the YouTube source
//! (#832: auto-install at the first YouTube need); this module is transport only.

use axum::{
    Json, Router,
    extract::State,
    routing::{get, post},
};

use crate::AppState;

pub(crate) fn router() -> Router<AppState> {
    Router::new()
        .route("/api/ytdlp/status", get(get_status))
        .route("/api/ytdlp/install", post(post_install))
}

pub async fn get_status(State(s): State<AppState>) -> Json<auris_sources::ytdlp::StatusReport> {
    let dd = s.data_dir.clone();
    let res = tokio::task::spawn_blocking(move || auris_sources::ytdlp::status(&dd)).await;
    Json(res.unwrap_or_else(|_| auris_sources::ytdlp::status(&s.data_dir)))
}

pub async fn post_install(State(s): State<AppState>) -> Json<serde_json::Value> {
    let dd = s.data_dir.clone();
    let res = tokio::task::spawn_blocking(move || auris_sources::ytdlp::install(&dd)).await;
    match res {
        Ok(Ok(i)) => Json(serde_json::to_value(i).unwrap_or_default()),
        Ok(Err(e)) => Json(serde_json::json!({ "installed": false, "error": e.to_string() })),
        Err(e) => Json(serde_json::json!({ "installed": false, "error": e.to_string() })),
    }
}
