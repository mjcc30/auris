//! Routes of the audio CD rip.

use axum::{
    Router,
    routing::{get, post},
};

use super::{get_status, post_eject, post_info, post_rip, post_stop};
use crate::AppState;

pub(crate) fn router() -> Router<AppState> {
    Router::new()
        .route("/api/ripcd/status", get(get_status))
        .route("/api/ripcd/info", post(post_info))
        .route("/api/ripcd/rip", post(post_rip))
        .route("/api/ripcd/stop", post(post_stop))
        .route("/api/ripcd/eject", post(post_eject))
}
