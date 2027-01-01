//! Settings (Nova-style Settings menu) and system routes.

mod backup;
mod control;
mod power;
mod restore;
mod system;

use axum::{
    Json, Router,
    extract::State,
    routing::{get, post, put},
};
use serde::Serialize;

use auris_core::{AurisError, ModulesSettings, MusicApps, MutexExt, RwLockExt, Settings};

use crate::{ApiError, ApiResult, AppState, auth, list_body};

pub(crate) fn router() -> Router<AppState> {
    Router::new()
        // the server process itself, for the command line — #896
        .merge(control::router())
        // system
        .route("/api/system/info", get(system::get_system_info))
        .route(
            "/api/system/update",
            get(system::get_update).post(system::post_update),
        )
        .route(
            "/api/system/update/channel",
            post(system::post_update_channel),
        )
        .route(
            "/api/system/update/restart",
            post(system::post_update_restart),
        )
        .route("/api/system/logs", get(system::get_logs))
        .route("/api/system/storage", get(system::get_storage))
        .route("/api/system/reset", post(system::post_reset))
        .route("/api/system/reboot", post(power::post_reboot))
        .route("/api/system/shutdown", post(power::post_shutdown))
        // settings (Settings menu, Volumio Nova style)
        .route("/api/settings", get(get_settings).put(put_settings))
        .route(
            "/api/stream-cache",
            get(get_stream_cache).delete(delete_stream_cache),
        )
        .route("/api/settings/modules", put(put_modules))
        .route("/api/music-apps", get(get_music_apps))
        // config backup / restore (#40)
        .route("/api/settings/backup", get(backup::get_backup))
        .route(
            "/api/settings/restore",
            list_body::limited(post(restore::post_restore), restore::MAX_BACKUP, "backup"),
        )
        .route(
            "/api/settings/backup/webdav",
            post(backup::post_backup_webdav),
        )
        .route(
            "/api/settings/restore/webdav",
            post(restore::post_restore_webdav),
        )
        .route("/api/alarms", get(get_alarms))
}

#[derive(Serialize)]
struct StreamCacheStatus {
    enabled: bool,
    bytes: u64,
    files: usize,
    quota_bytes: u64,
}

fn stream_cache_status(s: &AppState) -> ApiResult<Json<StreamCacheStatus>> {
    let (bytes, files, quota_bytes) = s.sources.stream_cache_info()?;
    let enabled = s.sources.stream_cache_enabled();
    Ok(Json(StreamCacheStatus {
        enabled,
        bytes,
        files,
        quota_bytes,
    }))
}

async fn get_stream_cache(State(s): State<AppState>) -> ApiResult<Json<StreamCacheStatus>> {
    stream_cache_status(&s)
}

async fn delete_stream_cache(State(s): State<AppState>) -> ApiResult<Json<StreamCacheStatus>> {
    s.sources.clear_stream_cache()?;
    stream_cache_status(&s)
}

async fn get_settings(State(s): State<AppState>) -> Json<Settings> {
    // secrets are never exposed in clear text (#97, #590)
    Json(auth::mask_secrets_out(s.settings.read_or_recover().clone()))
}

/// `GET /api/music-apps` (#1087): what the switches alone do not say.
async fn get_music_apps(State(s): State<AppState>) -> Json<MusicApps> {
    let bound = *s.bound_addr.read_or_recover();
    let lan_address = match bound {
        Some(a) if !a.ip().is_unspecified() => a.ip().to_string(),
        _ => crate::dlna_renderer::local_ip(),
    };
    Json(MusicApps {
        lan_address,
        web_port: bound.map_or(3000, |a| a.port()),
        mpd: s.mpd.status(),
    })
}

/// Alarm state (sleep timer / wake-up) for the UI.
#[derive(Serialize)]
struct AlarmsInfo {
    /// Current timer setting (minutes), if active.
    sleep_timer: Option<u32>,
    /// Seconds remaining before auto-pause, if armed.
    sleep_remaining_secs: Option<i64>,
    /// Wake-up time "HH:MM", if active.
    wake_time: Option<String>,
}

async fn get_alarms(State(s): State<AppState>) -> Json<AlarmsInfo> {
    let (timer, wake) = {
        let r = s.settings.read_or_recover();
        (r.playback.sleep_timer, r.playback.wake_time.clone())
    };
    let now = chrono::Utc::now().timestamp();
    let remaining = s
        .alarms
        .lock_or_recover()
        .sleep_deadline()
        .map(|d| (d - now).max(0));
    Json(AlarmsInfo {
        sleep_timer: timer,
        sleep_remaining_secs: remaining,
        wake_time: wake,
    })
}

async fn put_settings(
    State(s): State<AppState>,
    Json(new): Json<Settings>,
) -> ApiResult<Json<Settings>> {
    // secrets (#97, #590): "********" = unchanged, "" = removal
    let old = s.settings.read_or_recover().clone();
    let mut new = auth::normalize_secrets_in(new, &old);
    if let Err(e) = new.validate() {
        return Err(ApiError(AurisError::other(format!(
            "réglages invalides: {e}"
        ))));
    }
    new.system.device_name = new.system.device_name.trim().to_string();
    s.apply_settings(new.clone());
    s.persist_settings();
    Ok(Json(auth::mask_secrets_out(new)))
}

/// `PUT /api/settings/modules` (#155) — updates the core module toggles
/// (Flow, Automix, Sing, Cover Flow, AI badge, Rich Presence, offline),
/// validates the whole settings, persists config.toml and applies live.
async fn put_modules(
    State(s): State<AppState>,
    Json(new): Json<ModulesSettings>,
) -> ApiResult<Json<ModulesSettings>> {
    {
        let mut w = s.settings.write_or_recover();
        w.modules = new.clone();
        if let Err(e) = w.validate() {
            return Err(ApiError(AurisError::other(format!(
                "réglages invalides: {e}"
            ))));
        }
    }
    // applied live: the in-memory settings are already updated, every API
    // consumer and the UI see the new toggles immediately
    s.persist_settings();
    Ok(Json(new))
}
