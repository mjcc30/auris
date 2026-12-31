//! HTTP API handlers for `/api/cast/*` and `/cast/stream`.

use axum::body::{Body, Bytes};
use axum::extract::State;
use axum::http::header;
use axum::response::Response;
use axum::routing::{get, post};
use axum::{Json, Router};
use serde::Deserialize;

use auris_core::{BrowserFrame, PlayerState, RwLockExt};

use crate::{ApiError, ApiResult, AppState};

use super::hub::CastStatus;
use super::mdns::CastDevice;
use super::protocol::{CAST_PORT, f32_to_s16_le, l16_content_type};

pub(crate) fn protected_router() -> Router<AppState> {
    Router::new()
        .route("/api/cast/devices", get(get_devices))
        .route("/api/cast/scan", post(post_scan))
        .route("/api/cast/add", post(post_add))
        .route("/api/cast/connect", post(post_connect))
        .route("/api/cast/disconnect", post(post_disconnect))
        .route("/api/cast/output", post(post_output))
        .route("/api/cast/stop", post(post_stop))
}

/// The live PCM stream (#28): the Cast receiver sends no credentials.
pub(crate) fn public_router() -> Router<AppState> {
    Router::new().route("/cast/stream", get(get_stream))
}

pub(crate) fn api_err(msg: impl Into<String>) -> ApiError {
    ApiError(auris_core::AurisError::other(msg.into()))
}

#[derive(Deserialize)]
pub struct ScanBody {
    #[serde(default)]
    pub on: bool,
}

#[derive(Deserialize)]
pub struct IdBody {
    pub id: String,
}

#[derive(Deserialize)]
pub struct AddBody {
    pub host: String,
    #[serde(default)]
    pub port: Option<u16>,
    #[serde(default)]
    pub name: Option<String>,
}

fn cast_enabled(s: &AppState) -> bool {
    s.settings.read_or_recover().cast.enabled
}

pub async fn get_devices(State(s): State<AppState>) -> Json<CastStatus> {
    Json(s.cast.refresh(cast_enabled(&s)).await)
}

pub async fn post_scan(
    State(s): State<AppState>,
    Json(_b): Json<ScanBody>,
) -> ApiResult<Json<CastStatus>> {
    if !cast_enabled(&s) {
        return Ok(Json(
            s.cast
                .status(false, Some("cast désactivé dans les réglages".into())),
        ));
    }
    Ok(Json(s.cast.scan_once(true).await))
}

/// Parses a manual address (`192.168.1.50`, `192.168.1.50:8009`,
/// `http://tv.local:8009/`) into (host, port). `default_port` when absent.
pub fn parse_host_port(input: &str, default_port: u16) -> Option<(String, u16)> {
    let mut s = input.trim();
    if let Some(rest) = s.split("://").nth(1) {
        s = rest;
    }
    let s = s.trim_end_matches('/');
    let (host, port) = match s.rsplit_once(':') {
        Some((h, p)) => (h, p.parse::<u16>().ok()?),
        None => (s, default_port),
    };
    let host = host.trim().trim_matches(['[', ']']).to_string();
    if host.is_empty() || host.len() > 253 {
        return None;
    }
    Some((host, port))
}

/// Manual add (mDNS blocked by the router, fixed IP…): `id = manual:<host>:<port>`.
pub async fn post_add(
    State(s): State<AppState>,
    Json(b): Json<AddBody>,
) -> ApiResult<Json<CastStatus>> {
    let (host, port) = parse_host_port(&b.host, b.port.unwrap_or(CAST_PORT))
        .ok_or_else(|| api_err(format!("adresse invalide: '{}'", b.host)))?;
    let name = b.name.clone().unwrap_or_else(|| host.clone());
    s.cast.upsert_device(CastDevice {
        id: format!("manual:{host}:{port}"),
        name,
        host,
        port,
        model: String::new(),
        txt: Vec::new(),
    });
    Ok(Json(s.cast.refresh(cast_enabled(&s)).await))
}

pub async fn post_connect(
    State(s): State<AppState>,
    Json(b): Json<IdBody>,
) -> ApiResult<Json<CastStatus>> {
    s.cast.connect(&b.id).await.map_err(api_err)?;
    Ok(Json(s.cast.refresh(cast_enabled(&s)).await))
}

pub async fn post_disconnect(State(s): State<AppState>) -> ApiResult<Json<CastStatus>> {
    s.cast.disconnect().await;
    Ok(Json(s.cast.refresh(cast_enabled(&s)).await))
}

pub async fn post_output(
    State(s): State<AppState>,
    Json(b): Json<IdBody>,
) -> ApiResult<Json<PlayerState>> {
    Ok(Json(s.cast.set_output(&s, &b.id).await?))
}

pub async fn post_stop(State(s): State<AppState>) -> ApiResult<Json<PlayerState>> {
    Ok(Json(s.cast.stop_output(&s).await?))
}

/// Live PCM stream fetched by the Cast receiver (public route like the DLNA
/// speaker — the receiver sends no credentials). f32 post-gain -> s16le,
/// chunked transfer encoding.
pub async fn get_stream(State(s): State<AppState>) -> Response {
    let (rate, channels) = s.engine.browser_spec().unwrap_or((44100, 2));
    let ct = l16_content_type(rate, channels);
    let rx = s.engine.browser_tx.subscribe();
    let stream = futures_util::stream::unfold(rx, |mut rx| async move {
        loop {
            match rx.recv().await {
                Ok(BrowserFrame::Pcm(samples)) => {
                    return Some((
                        Ok::<Bytes, std::convert::Infallible>(Bytes::from(f32_to_s16_le(&samples))),
                        rx,
                    ));
                }
                // format change: the reload watcher re-LOADs with the new content type;
                // a Cast receiver has no way to drop the sound it holds
                Ok(BrowserFrame::Spec { .. } | BrowserFrame::Flush) => continue,
                Err(tokio::sync::broadcast::error::RecvError::Lagged(_)) => continue,
                Err(tokio::sync::broadcast::error::RecvError::Closed) => return None,
            }
        }
    });
    Response::builder()
        .header(header::CONTENT_TYPE, ct)
        .header(header::CACHE_CONTROL, "no-store")
        .body(Body::from_stream(stream))
        .unwrap_or_else(|_| Response::new(Body::empty()))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parse_host_port_28() {
        assert_eq!(
            parse_host_port("192.168.1.50", 8009),
            Some(("192.168.1.50".to_string(), 8009))
        );
        assert_eq!(
            parse_host_port("192.168.1.50:8010", 8009),
            Some(("192.168.1.50".to_string(), 8010))
        );
        assert_eq!(
            parse_host_port("http://tv.local:8009/", 8009),
            Some(("tv.local".to_string(), 8009))
        );
        assert_eq!(
            parse_host_port("tv.local", 8009),
            Some(("tv.local".to_string(), 8009))
        );
        assert!(parse_host_port("", 8009).is_none());
        assert!(parse_host_port("host:notaport", 8009).is_none());
        assert!(parse_host_port(":8009", 8009).is_none());
    }
}
