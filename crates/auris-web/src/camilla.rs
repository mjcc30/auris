//! CamillaDSP bridge (#82) — control API: live instance status,
//! profile selection, re-probe. The settings themselves go through
//! `PUT /api/settings` (section `camilla`), which triggers `engine.apply_camilla`.

use axum::{
    Json, Router,
    extract::State,
    routing::{get, post},
};
use serde::{Deserialize, Serialize};

use auris_core::{CamillaSettings, CamillaStatus, RwLockExt};
use auris_player::camilla_probe;

use crate::{ApiError, ApiResult, AppState};

/// Response of `GET /api/camilla/status`.
#[derive(Serialize)]
pub struct CamillaStatusResponse {
    /// Current settings (`camilla` section of `/api/settings`).
    pub settings: CamillaSettings,
    /// Live probe of the instance (`None` if the bridge is disabled).
    pub live: Option<CamillaStatus>,
    /// Last status applied by the engine (effective delegation).
    pub engine: CamillaStatus,
    /// true = the engine currently routes the stream to CamillaDSP.
    pub delegated: bool,
    /// Current output device of the engine.
    pub device: Option<String>,
}

fn current_response(s: &AppState, live: Option<CamillaStatus>) -> CamillaStatusResponse {
    let settings = s.settings.read_or_recover().camilla.clone();
    CamillaStatusResponse {
        engine: s.engine.camilla_status(),
        delegated: s.engine.dsp_external(),
        device: s.engine.state().audio_device,
        live,
        settings,
    }
}

/// `GET /api/camilla/status` — live probe + status applied by the engine.
async fn get_status(State(s): State<AppState>) -> Json<CamillaStatusResponse> {
    let url = s.settings.read_or_recover().camilla.ws_url.clone();
    let enabled = s.settings.read_or_recover().camilla.enabled;
    let live = if enabled {
        Some(camilla_probe(url.trim()).await)
    } else {
        None
    };
    Json(current_response(&s, live))
}

#[derive(Deserialize)]
pub struct ProfileBody {
    pub name: String,
}

/// `POST /api/camilla/profile { "name": "salon.yml" }` — selects the profile
/// active on the CamillaDSP side, persists it in settings and reapplies the bridge.
async fn post_profile(
    State(s): State<AppState>,
    Json(b): Json<ProfileBody>,
) -> ApiResult<Json<CamillaStatusResponse>> {
    let name = b.name.trim().to_string();
    if name.is_empty() || name.len() > 128 {
        return Err(ApiError(auris_core::AurisError::other(
            "nom de profil invalide (1-128 caractères)",
        )));
    }
    {
        let mut w = s.settings.write_or_recover();
        w.camilla.profile = Some(name);
        if let Err(e) = w.validate() {
            return Err(ApiError(auris_core::AurisError::other(format!(
                "réglages invalides: {e}"
            ))));
        }
    }
    s.persist_settings();
    // reapply the bridge (probe + SetConfigName + routing)
    let c = s.settings.read_or_recover().camilla.clone();
    s.engine.apply_camilla(&c);
    // wait for the engine to have processed the command (probe + SetConfigName), ~3 s max
    let want = c.profile.clone();
    for _ in 0..30 {
        let eng = s.engine.camilla_status();
        if !eng.reachable || eng.active_profile == want {
            break;
        }
        tokio::time::sleep(std::time::Duration::from_millis(100)).await;
    }
    let live = if c.enabled {
        Some(camilla_probe(c.ws_url.trim()).await)
    } else {
        None
    };
    Ok(Json(current_response(&s, live)))
}

/// `POST /api/camilla/refresh` — re-probe the instance and reapply the bridge
/// (useful after a CamillaDSP restart).
async fn post_refresh(State(s): State<AppState>) -> Json<CamillaStatusResponse> {
    let c = s.settings.read_or_recover().camilla.clone();
    s.engine.apply_camilla(&c);
    let live = if c.enabled {
        Some(camilla_probe(c.ws_url.trim()).await)
    } else {
        None
    };
    Json(current_response(&s, live))
}

pub fn router() -> Router<AppState> {
    Router::new()
        .route("/api/camilla/status", get(get_status))
        .route("/api/camilla/profile", post(post_profile))
        .route("/api/camilla/refresh", post(post_refresh))
}
