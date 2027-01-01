//! Routes and HTTP handlers of the Bluetooth output.

use axum::{
    Json, Router,
    extract::State,
    routing::{get, post},
};
use serde::Deserialize;

use auris_core::PlayerState;

use super::{BtOutput, BtStatus, parse::alsa_to_mac};
use crate::{ApiResult, AppState};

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

fn with_outputs(s: &AppState, mut st: BtStatus) -> BtStatus {
    st.bt_outputs = s
        .list_devices()
        .into_iter()
        .filter(|d| d.is_bluetooth)
        .map(|d| BtOutput {
            mac: alsa_to_mac(&d.name),
            name: d.name,
            is_default: d.is_default,
        })
        .collect();
    st
}

#[derive(Deserialize)]
struct ScanBody {
    #[serde(default)]
    on: bool,
}

#[derive(Deserialize)]
struct MacBody {
    mac: String,
    #[serde(default)]
    trusted: bool,
}

async fn get_status(State(s): State<AppState>) -> Json<BtStatus> {
    Json(with_outputs(&s, s.bt.refresh().await))
}

async fn post_scan(
    State(s): State<AppState>,
    Json(b): Json<ScanBody>,
) -> ApiResult<Json<BtStatus>> {
    Ok(Json(with_outputs(&s, s.bt.scan(b.on).await?)))
}

async fn post_pair(State(s): State<AppState>, Json(b): Json<MacBody>) -> ApiResult<Json<BtStatus>> {
    Ok(Json(with_outputs(&s, s.bt.pair(&b.mac).await?)))
}

async fn post_connect(
    State(s): State<AppState>,
    Json(b): Json<MacBody>,
) -> ApiResult<Json<BtStatus>> {
    Ok(Json(with_outputs(&s, s.bt.connect(&b.mac).await?)))
}

async fn post_disconnect(
    State(s): State<AppState>,
    Json(b): Json<MacBody>,
) -> ApiResult<Json<BtStatus>> {
    Ok(Json(with_outputs(&s, s.bt.disconnect(&b.mac).await?)))
}

async fn post_trust(
    State(s): State<AppState>,
    Json(b): Json<MacBody>,
) -> ApiResult<Json<BtStatus>> {
    Ok(Json(with_outputs(&s, s.bt.trust(&b.mac, b.trusted).await?)))
}

async fn post_remove(
    State(s): State<AppState>,
    Json(b): Json<MacBody>,
) -> ApiResult<Json<BtStatus>> {
    Ok(Json(with_outputs(&s, s.bt.remove(&b.mac).await?)))
}

async fn post_output(
    State(s): State<AppState>,
    Json(b): Json<MacBody>,
) -> ApiResult<Json<PlayerState>> {
    Ok(Json(s.bt.set_output(&s, &b.mac).await?))
}
