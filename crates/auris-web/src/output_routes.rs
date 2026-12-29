//! Audio output routes: devices, exclusive mode and DoP setup of the DAC.

use axum::{
    Json, Router,
    extract::State,
    routing::{get, post},
};
use serde::{Deserialize, Serialize};

use auris_core::OutputMode;
use auris_player::{wasapi_dop, wasapi_exclusive};

use crate::{ApiError, ApiResult, AppState};

pub(crate) fn router() -> Router<AppState> {
    Router::new()
        .route("/api/audio/devices", get(get_devices))
        // audio inputs (line-in #75): available capture devices
        .route("/api/audio/input-devices", get(get_input_devices))
        .route("/api/audio/device", post(post_device))
        .route("/api/audio/dop-status", get(get_dop_status))
        .route("/api/audio/exclusive", post(post_exclusive))
        .route("/api/audio/dop-setup", post(post_dop_setup))
        .route("/api/audio/restart-audio", post(post_restart_audio))
}

#[derive(Deserialize)]
struct DeviceBody {
    name: Option<String>,
}

async fn get_devices(State(s): State<AppState>) -> Json<Vec<auris_core::AudioDeviceInfo>> {
    Json(s.list_devices())
}

/// Available audio (capture) inputs — line-in source #75.
async fn get_input_devices() -> Json<serde_json::Value> {
    Json(serde_json::json!(
        auris_sources::linein::input_devices()
            .into_iter()
            .map(|(name, is_default)| serde_json::json!({ "name": name, "is_default": is_default }))
            .collect::<Vec<_>>()
    ))
}
async fn post_device(
    State(s): State<AppState>,
    Json(b): Json<DeviceBody>,
) -> ApiResult<Json<auris_core::PlayerState>> {
    // Validates the name against the real device list: an unknown name
    // (unplugged DAC, typo) -> 400 with the list of known names.
    let resolved = auris_player::resolve_device_name(&s.list_devices(), b.name.as_deref())
        .map_err(ApiError)?;
    s.engine.select_device(resolved.clone());
    // Choosing a DAC = local playback on it; we persist it for the next
    // startup (otherwise the output would follow the Windows default on restart).
    s.persist_player(resolved, OutputMode::Local);
    Ok(Json(s.engine.state()))
}

// ---------- DoP / WASAPI (Windows): DAC status + setting from the UI ----------

#[derive(Serialize)]
struct DopDeviceStatus {
    name: String,
    /// Live endpoint mix format (what the engine currently delivers).
    mix: Option<wasapi_dop::MixFormat>,
    /// Persisted Default Format (registry): will be adopted on next
    /// DAC replug / audio service restart.
    default_format: Option<wasapi_dop::MixFormat>,
}

#[derive(Serialize)]
struct DopStatus {
    windows: bool,
    current_device: Option<String>,
    devices: Vec<DopDeviceStatus>,
    /// Does the current device accept at least one WASAPI exclusive format?
    exclusive_supported: bool,
    /// Requested exclusive mode (config) — applied to the next stream.
    exclusive_enabled: bool,
}

async fn get_dop_status(State(s): State<AppState>) -> Json<DopStatus> {
    let current_device = s.engine.state().audio_device;
    let devices = wasapi_dop::all_mix_formats()
        .into_iter()
        .map(|(name, mix)| DopDeviceStatus {
            default_format: wasapi_dop::device_default_format(Some(&name)),
            mix: Some(mix),
            name,
        })
        .collect();
    let exclusive_supported = wasapi_exclusive::probe_any(current_device.as_deref());
    let exclusive_enabled = s.engine.exclusive_enabled();
    Json(DopStatus {
        windows: cfg!(target_os = "windows"),
        current_device,
        devices,
        exclusive_supported,
        exclusive_enabled,
    })
}

#[derive(Deserialize)]
struct DopSetupBody {
    device: Option<String>,
    rate: u32,
}

#[derive(Serialize)]
struct DopSetupResp {
    ok: bool,
    applied: bool,
    rate: u32,
    device: Option<String>,
    mix: Option<wasapi_dop::MixFormat>,
    message: String,
}

#[derive(Deserialize)]
struct ExclusiveBody {
    enabled: bool,
}

/// Enables/disables WASAPI exclusive mode (bit-perfect) and persists it.
async fn post_exclusive(
    State(s): State<AppState>,
    Json(b): Json<ExclusiveBody>,
) -> ApiResult<Json<serde_json::Value>> {
    s.engine.set_exclusive(b.enabled);
    if let Some(sink) = &s.exclusive_sink {
        sink(b.enabled);
    }
    Ok(Json(
        serde_json::json!({ "ok": true, "enabled": b.enabled }),
    ))
}

async fn post_dop_setup(
    State(s): State<AppState>,
    Json(b): Json<DopSetupBody>,
) -> Json<DopSetupResp> {
    let device = b.device.or_else(|| s.engine.state().audio_device);
    let name = device.as_deref();
    match wasapi_dop::ensure_dop_carrier(name, b.rate) {
        Ok(applied) => {
            let mix = wasapi_dop::device_mix_format(name);
            let message = if applied {
                format!(
                    "Default Format écrit en 24 bits / {} Hz — rebranchez le DAC USB ou redémarrez le service Audio Windows pour l'appliquer.",
                    b.rate
                )
            } else {
                format!(
                    "Default Format déjà en 24 bits / {} Hz (mix actuel : {}).",
                    b.rate,
                    mix.map(|m| m.to_string())
                        .unwrap_or_else(|| "inconnu".into())
                )
            };
            Json(DopSetupResp {
                ok: true,
                applied,
                rate: b.rate,
                device,
                mix,
                message,
            })
        }
        Err(e) => Json(DopSetupResp {
            ok: false,
            applied: false,
            rate: b.rate,
            device,
            mix: None,
            message: e,
        }),
    }
}

/// Restarts the Windows Audio service elevated (UAC) to apply
/// the persisted Default Format immediately, without replugging the DAC.
async fn post_restart_audio() -> Json<serde_json::Value> {
    match wasapi_dop::restart_audio_service() {
        Ok(message) => Json(serde_json::json!({ "ok": true, "message": message })),
        Err(e) => Json(serde_json::json!({ "ok": false, "message": e })),
    }
}
