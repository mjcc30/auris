//! `/api/system/*`: build info, self-update, storage, logs, factory reset, power.

use axum::{
    Json,
    extract::{Query, State},
    http::{StatusCode, header},
    response::{IntoResponse, Response},
};
use serde::{Deserialize, Serialize};

use auris_core::{AurisError, Settings};

use crate::{ApiError, ApiResult, AppState, PowerAction, strip_ansi};

#[derive(Serialize)]
pub(super) struct SystemInfo {
    name: &'static str,
    version: &'static str,
    /// Build stamp (#192): `git describe --tags --always --dirty` at
    /// compile time (e.g. "v0.8.0-12-g970d363" or "970d363-dirty").
    git: &'static str,
    /// Build date of the binary, format "2026-11-30 21:05 UTC".
    build_time: String,
    os: &'static str,
    arch: &'static str,
    target: String,
    uptime_secs: i64,
    track_count: usize,
    source_count: usize,
    audio_device: Option<String>,
}

/// Build date formatted from the timestamp embedded by build.rs (#192).
fn build_time_string() -> String {
    let secs: i64 = env!("AURIS_BUILD_UNIX").parse().unwrap_or(0);
    chrono::DateTime::from_timestamp(secs, 0)
        .map(|d| d.format("%Y-%m-%d %H:%M UTC").to_string())
        .unwrap_or_else(|| "inconnue".into())
}

pub(super) async fn get_system_info(State(s): State<AppState>) -> Json<SystemInfo> {
    let st = s.engine.state();
    Json(SystemInfo {
        name: "Auris",
        version: env!("CARGO_PKG_VERSION"),
        git: env!("AURIS_GIT_DESCRIBE"),
        build_time: build_time_string(),
        os: std::env::consts::OS,
        arch: std::env::consts::ARCH,
        target: format!("{}-{}", std::env::consts::ARCH, std::env::consts::OS),
        uptime_secs: chrono::Utc::now().timestamp() - s.started_at,
        track_count: s.library.track_count(),
        source_count: s.sources.list().len(),
        audio_device: st.audio_device,
    })
}

#[derive(Debug, Deserialize)]
pub(super) struct UpdateQuery {
    /// Force a fresh GitHub check even when a cached `last_check` exists (#402).
    #[serde(default)]
    pub refresh: bool,
}

pub(super) async fn get_update(
    State(s): State<AppState>,
    Query(q): Query<UpdateQuery>,
) -> Json<serde_json::Value> {
    // #402: `?refresh=true` forces a fresh check (UI "Check for updates" button);
    // without it the cached `last_check` is served (background polling stays cheap).
    if !q.refresh
        && let Some(i) = s.updater.last_check()
    {
        return Json(serde_json::to_value(i).unwrap_or_default());
    }
    let updater = s.updater.clone();
    // #309: check_lenient never fails — a check error becomes a well-formed
    // UpdateInfo with the `error` field set (never "vundefined" in the UI).
    let res = tokio::task::spawn_blocking(move || updater.check_lenient()).await;
    let info = match res {
        Ok(i) => i,
        Err(e) => auris_core::UpdateInfo::errored(
            s.updater.config.current_version.clone(),
            s.updater.channel().as_str(),
            format!("{e}"),
        ),
    };
    Json(serde_json::to_value(info).unwrap_or_default())
}

/// POST /api/system/update/channel — switch the update channel at runtime
/// and persist it to config.toml (#309).
pub(super) async fn post_update_channel(
    State(s): State<AppState>,
    Json(body): Json<serde_json::Value>,
) -> Json<serde_json::Value> {
    let ch = auris_updater::UpdateChannel::parse(body["channel"].as_str().unwrap_or(""));
    s.updater.set_channel(ch);
    if let Some(sink) = &s.channel_sink {
        sink(ch.as_str().to_string());
    }
    Json(serde_json::json!({ "ok": true, "channel": ch.as_str() }))
}

/// POST /api/system/update/restart — restart the auris service after an
/// install (#309): privileged helper on system installs, else systemctl.
pub(super) async fn post_update_restart(State(s): State<AppState>) -> Json<serde_json::Value> {
    let updater = s.updater.clone();
    let res = tokio::task::spawn_blocking(move || updater.restart_service()).await;
    match res {
        Ok(Ok(m)) => Json(serde_json::json!({ "ok": true, "message": m })),
        Ok(Err(e)) => Json(serde_json::json!({ "ok": false, "message": format!("{e:#}") })),
        Err(e) => Json(serde_json::json!({ "ok": false, "message": e.to_string() })),
    }
}

pub(super) async fn post_update(State(s): State<AppState>) -> Json<serde_json::Value> {
    let updater = s.updater.clone();
    let res = tokio::task::spawn_blocking(move || updater.update()).await;
    match res {
        Ok(Ok(i)) => {
            Json(serde_json::json!({ "updated": true, "info": i, "restart_required": true }))
        }
        Ok(Err(e)) => Json(serde_json::json!({ "updated": false, "error": format!("{e:#}") })),
        Err(e) => Json(serde_json::json!({ "updated": false, "error": format!("{e:#}") })),
    }
}

// ---------- Advanced system ----------

#[derive(Serialize)]
pub(super) struct StorageInfo {
    data_dir: String,
    used_bytes: u64,
    total_bytes: u64,
    free_bytes: u64,
}

pub(super) async fn get_storage(State(s): State<AppState>) -> Json<StorageInfo> {
    let used: u64 = walkdir::WalkDir::new(&s.data_dir)
        .into_iter()
        .filter_map(|e| e.ok())
        .filter(|e| e.file_type().is_file())
        .map(|e| e.metadata().map(|m| m.len()).unwrap_or(0))
        .sum();
    Json(StorageInfo {
        data_dir: s.data_dir.display().to_string(),
        used_bytes: used,
        total_bytes: fs2::total_space(&s.data_dir).unwrap_or(0),
        free_bytes: fs2::available_space(&s.data_dir).unwrap_or(0),
    })
}

pub(super) async fn get_logs(State(s): State<AppState>) -> Response {
    match &s.log_path {
        Some(p) if p.exists() => {
            let content = std::fs::read_to_string(p).unwrap_or_default();
            // strips ANSI sequences (colors) for a clean display in the UI
            let clean = strip_ansi(&content);
            let tail: Vec<&str> = clean.lines().rev().take(400).collect();
            let body = tail.into_iter().rev().collect::<Vec<_>>().join("\n");
            ([(header::CONTENT_TYPE, "text/plain; charset=utf-8")], body).into_response()
        }
        _ => (
            StatusCode::NOT_FOUND,
            Json(serde_json::json!({ "error": "journalisation fichier inactive" })),
        )
            .into_response(),
    }
}

#[derive(Deserialize)]
pub(super) struct ResetBody {
    confirm: String,
}

/// Factory reset: deletes the library (sled tracks + playlists),
/// resets sources and settings to zero. The network config (port/host) is
/// kept. A restart is recommended afterwards.
pub(super) async fn post_reset(
    State(s): State<AppState>,
    Json(b): Json<ResetBody>,
) -> ApiResult<Json<serde_json::Value>> {
    if b.confirm != "RESET" {
        return Err(ApiError(AurisError::other(
            "confirmation requise: envoyer {\"confirm\": \"RESET\"}",
        )));
    }
    let lib = s.data_dir.join("library");
    if lib.exists() {
        std::fs::remove_dir_all(&lib)
            .map_err(|e| ApiError(AurisError::other(format!("reset: {e}"))))?;
    }
    // sources emptied + default settings, persisted via the sinks
    if let Some(sink) = &s.sources_sink {
        sink(Vec::new());
    }
    {
        let mut w = s.settings.write().unwrap();
        *w = Settings::default();
    }
    s.sources
        .set_stream_cache_enabled(Settings::default().playback.stream_cache_enabled);
    s.persist_settings();
    s.engine.apply_playback(&Settings::default().playback);
    Ok(Json(serde_json::json!({
        "ok": true,
        "restart_recommended": true,
        "note": "bibliothèque, playlists, liens de partage, sources et réglages remis à zéro"
    })))
}

type PowerResult = Result<Json<serde_json::Value>, (StatusCode, Json<serde_json::Value>)>;

pub(super) async fn post_reboot(State(s): State<AppState>) -> PowerResult {
    power(s, PowerAction::Reboot).await
}

pub(super) async fn post_shutdown(State(s): State<AppState>) -> PowerResult {
    power(s, PowerAction::Shutdown).await
}

async fn power(s: AppState, action: PowerAction) -> PowerResult {
    if !s.power_control {
        return Err((
            StatusCode::FORBIDDEN,
            Json(serde_json::json!({
                "error": "redémarrer/éteindre est désactivé : passer `power_control = true` dans config.toml"
            })),
        ));
    }
    if let Some(ops) = &s.power_ops {
        ops(action);
    } else {
        real_power(action);
    }
    let name = match action {
        PowerAction::Reboot => "reboot",
        PowerAction::Shutdown => "shutdown",
    };
    Ok(Json(serde_json::json!({ "ok": true, "action": name })))
}

/// Launches the real OS power command (detached).
fn real_power(action: PowerAction) {
    #[cfg(unix)]
    {
        let (prog, args): (&str, &[&str]) = match action {
            PowerAction::Reboot => ("reboot", &[]),
            PowerAction::Shutdown => ("shutdown", &["-h", "now"]),
        };
        let _ = std::process::Command::new(prog).args(args).spawn();
    }
    #[cfg(windows)]
    {
        let args: &[&str] = match action {
            PowerAction::Reboot => &["/r", "/t", "0"],
            PowerAction::Shutdown => &["/s", "/t", "0"],
        };
        let _ = std::process::Command::new("shutdown").args(args).spawn();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn update_query_refresh_default_false_402() {
        let q: UpdateQuery = serde_urlencoded::from_str("").unwrap();
        assert!(!q.refresh);
        let q: UpdateQuery = serde_urlencoded::from_str("refresh=true").unwrap();
        assert!(q.refresh);
    }
}
