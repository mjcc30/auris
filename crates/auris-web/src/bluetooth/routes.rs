//! Routes of the Bluetooth output.

use axum::{
    Router,
    routing::{get, post},
};

use super::{
    get_status, post_connect, post_disconnect, post_output, post_pair, post_remove, post_scan,
    post_trust,
};
use crate::AppState;

pub(crate) fn router() -> Router<AppState> {
    Router::new()
        .route("/api/bluetooth/status", get(get_status))
        .route("/api/bluetooth/scan", post(post_scan))
        .route("/api/bluetooth/pair", post(post_pair))
        .route("/api/bluetooth/connect", post(post_connect))
        .route("/api/bluetooth/disconnect", post(post_disconnect))
        .route("/api/bluetooth/trust", post(post_trust))
        .route("/api/bluetooth/remove", post(post_remove))
        .route("/api/bluetooth/output", post(post_output))
}
