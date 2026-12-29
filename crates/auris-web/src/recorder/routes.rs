//! Routes of the radio recorder, and of the removal of a local file.

use axum::{
    Router,
    routing::{delete, get, post},
};

use super::{delete_file, delete_local_file, get_status, post_start, post_stop};
use crate::AppState;

pub(crate) fn router() -> Router<AppState> {
    Router::new()
        .route("/api/radio/record/status", get(get_status))
        .route("/api/radio/record/start", post(post_start))
        .route("/api/radio/record/stop", post(post_stop))
        .route("/api/radio/record/file", delete(delete_file))
        .route("/api/browse/file", delete(delete_local_file))
}
