//! Config backup / restore (#40): ZIP download and upload, WebDAV push and pull.

use axum::{Json, body::Bytes, extract::State, response::Response};
use serde::Deserialize;

use std::collections::BTreeMap;

use auris_core::{
    AppQueue, AurisError, Bookmark, Favorites, HistoryEntry, Pins, Playlist, Settings, ShareLink,
    ZipWriter, read_zip,
};

use crate::{ApiResult, AppState, export_routes::zip_response};

#[derive(Deserialize)]
pub(super) struct WebdavBody {
    /// WebDAV base URL (backup) or full file URL (restore).
    url: String,
    /// File name for the WebDAV upload (default: `auris-backup-<ts>.zip`).
    #[serde(default)]
    name: Option<String>,
    #[serde(default)]
    user: Option<String>,
    #[serde(default)]
    password: Option<String>,
}

/// Builds the backup ZIP: manifest + config.toml + user data
/// (favorites, pins, playlists, history, shares, queue, ratings and bookmarks
/// of the apps, settings).
/// The library index (sled `tracks`/`albums`...) is NOT included:
/// it is rebuilt by a scan.
fn build_backup_zip(s: &AppState) -> ApiResult<Vec<u8>> {
    let jerr = |e: serde_json::Error| AurisError::other(format!("json: {e}"));
    let mut z = ZipWriter::new();
    let manifest = serde_json::json!({
        "app": "auris",
        "version": env!("CARGO_PKG_VERSION"),
        "created_at": chrono::Utc::now().timestamp(),
        "includes": ["config.toml", "favorites", "pins", "playlists", "history", "shares", "app_queue", "ratings", "bookmarks", "settings"],
    });
    z.add_file("manifest.json", manifest.to_string().as_bytes());
    if let Ok(cfg) = std::fs::read(s.data_dir.join("config.toml")) {
        z.add_file("config.toml", &cfg);
    }
    let lib = &s.library;
    z.add_file(
        "data/favorites.json",
        &serde_json::to_vec(&lib.favorites()).map_err(jerr)?,
    );
    z.add_file(
        "data/pins.json",
        &serde_json::to_vec(&lib.pins()).map_err(jerr)?,
    );
    z.add_file(
        "data/playlists.json",
        &serde_json::to_vec(&lib.playlists()).map_err(jerr)?,
    );
    z.add_file(
        "data/history.json",
        &serde_json::to_vec(&lib.history(500)).map_err(jerr)?,
    );
    z.add_file(
        "data/shares.json",
        &serde_json::to_vec(&lib.shares()).map_err(jerr)?,
    );
    z.add_file(
        "data/app_queue.json",
        &serde_json::to_vec(&lib.app_queue()).map_err(jerr)?,
    );
    z.add_file(
        "data/ratings.json",
        &serde_json::to_vec(&lib.ratings()).map_err(jerr)?,
    );
    z.add_file(
        "data/bookmarks.json",
        &serde_json::to_vec(&lib.bookmarks()).map_err(jerr)?,
    );
    let settings = s.settings.read().unwrap_or_else(|e| e.into_inner()).clone();
    z.add_file(
        "data/settings.json",
        &serde_json::to_vec(&settings).map_err(jerr)?,
    );
    Ok(z.finish())
}

/// Validates and atomically restores `config.toml`, aborting if `.bak` fails (#702).
/// `true` when the restored file switches MPD off by its port.
fn restore_config_file(s: &AppState, data: &[u8]) -> ApiResult<bool> {
    if let Some(sink) = &s.config_restore_sink {
        return sink(data)
            .map_err(|e| AurisError::other(format!("config.toml invalide: {e}")).into());
    }
    let text = std::str::from_utf8(data)
        .map_err(|e| AurisError::other(format!("config.toml invalide (UTF-8): {e}")))?;
    if text.trim().is_empty() {
        return Err(AurisError::other("config.toml invalide: fichier vide").into());
    }
    let dst = s.data_dir.join("config.toml");
    if dst.exists() {
        std::fs::copy(&dst, s.data_dir.join("config.toml.bak"))
            .map_err(|e| AurisError::other(format!("sauvegarde config.toml.bak: {e}")))?;
    }
    auris_core::write_atomic(&dst, data)
        .map_err(|e| AurisError::other(format!("ecriture config.toml: {e}")))?;
    // only the binary reads config.toml: it provides the sink above
    Ok(false)
}

/// Restores a backup ZIP produced by [`build_backup_zip`].
fn restore_from_zip(s: &AppState, bytes: &[u8]) -> ApiResult<Json<serde_json::Value>> {
    let entries = read_zip(bytes).map_err(|e| AurisError::other(format!("zip illisible: {e}")))?;
    let n_files = entries.len();
    let jerr = |e: serde_json::Error| AurisError::other(format!("json: {e}"));
    let mut restored = serde_json::Map::new();
    let mut config_restored = false;
    let mut mpd_off_by_port = false;
    // Validate and restore config.toml first so a bad config never leaves partial data.
    if let Some((_, data)) = entries.iter().find(|(n, _)| n == "config.toml") {
        mpd_off_by_port = restore_config_file(s, data)?;
        config_restored = true;
    }
    for (name, data) in &entries {
        match name.as_str() {
            "config.toml" => {}
            "data/favorites.json" => {
                let f: Favorites = serde_json::from_slice(data).map_err(jerr)?;
                s.library.restore_favorites(&f)?;
                restored.insert("favorites".into(), true.into());
            }
            "data/pins.json" => {
                let p: Pins = serde_json::from_slice(data).map_err(jerr)?;
                s.library.restore_pins(&p)?;
                restored.insert("pins".into(), true.into());
            }
            "data/playlists.json" => {
                let ps: Vec<Playlist> = serde_json::from_slice(data).map_err(jerr)?;
                s.library.restore_playlists(&ps)?;
                restored.insert("playlists".into(), ps.len().into());
            }
            "data/history.json" => {
                let h: Vec<HistoryEntry> = serde_json::from_slice(data).map_err(jerr)?;
                s.library.restore_history(&h)?;
                restored.insert("history".into(), h.len().into());
            }
            "data/shares.json" => {
                let ss: Vec<ShareLink> = serde_json::from_slice(data).map_err(jerr)?;
                s.library.restore_shares(&ss)?;
                restored.insert("shares".into(), ss.len().into());
            }
            "data/app_queue.json" => {
                let queue: Option<AppQueue> = serde_json::from_slice(data).map_err(jerr)?;
                s.library.set_app_queue(queue.as_ref())?;
                restored.insert("app_queue".into(), true.into());
            }
            "data/ratings.json" => {
                let ratings: BTreeMap<String, u8> = serde_json::from_slice(data).map_err(jerr)?;
                s.library.restore_ratings(&ratings)?;
                restored.insert("ratings".into(), ratings.len().into());
            }
            "data/bookmarks.json" => {
                let bs: Vec<Bookmark> = serde_json::from_slice(data).map_err(jerr)?;
                s.library.restore_bookmarks(&bs)?;
                restored.insert("bookmarks".into(), bs.len().into());
            }
            "data/settings.json" => {
                // settings are applied in memory; config.toml persistence
                // will follow via the next PUT /api/settings.
                let st: Settings = serde_json::from_slice(data).map_err(jerr)?;
                s.sources
                    .set_stream_order(st.sources.effective_stream_order());
                *s.settings.write().unwrap_or_else(|e| e.into_inner()) = st;
                restored.insert("settings".into(), true.into());
            }
            _ => {}
        }
    }
    // a backup made before the switch holds `mpd_port = 0` and no setting for it
    let mpd_server = {
        let mut settings = s.settings.write().unwrap_or_else(|e| e.into_inner());
        settings.network.mpd_server &= !mpd_off_by_port;
        settings.network.mpd_server
    };
    s.apply_mpd(mpd_server);
    Ok(Json(serde_json::json!({
        "files": n_files,
        "restored": restored,
        "config_restored": config_restored,
    })))
}

/// `GET /api/settings/backup` — downloadable ZIP of config + data.
pub(super) async fn get_backup(State(s): State<AppState>) -> ApiResult<Response> {
    let bytes = build_backup_zip(&s)?;
    let ts = chrono::Utc::now().format("%Y%m%d-%H%M%S");
    Ok(zip_response(bytes, &format!("auris-backup-{ts}.zip")))
}

/// `POST /api/settings/restore` — body = the backup ZIP (application/zip).
pub(super) async fn post_restore(
    State(s): State<AppState>,
    body: Bytes,
) -> ApiResult<Json<serde_json::Value>> {
    if body.is_empty() {
        return Err(AurisError::other("corps vide (ZIP de sauvegarde attendu)").into());
    }
    restore_from_zip(&s, &body)
}

/// Sends a ZIP to a WebDAV server (PUT, optional Basic auth).
fn webdav_put(
    url: &str,
    bytes: Vec<u8>,
    user: &Option<String>,
    password: &Option<String>,
) -> Result<(), String> {
    let url = auris_core::check_fetch_url(url).map_err(|e| e.to_string())?;
    let mut req = reqwest::blocking::Client::builder()
        .timeout(std::time::Duration::from_secs(60))
        .redirect(auris_sources::redirect_policy())
        .build()
        .map_err(|e| e.to_string())?
        .put(url)
        .body(bytes);
    if let (Some(u), Some(p)) = (user, password) {
        req = req.basic_auth(u, Some(p));
    }
    let r = req
        .send()
        .map_err(|e| format!("PUT {}: {}", auris_core::public_link(url), e.without_url()))?;
    if !r.status().is_success() {
        return Err(format!(
            "PUT {} -> {}",
            auris_core::public_link(url),
            r.status()
        ));
    }
    Ok(())
}

/// Fetches a file from a WebDAV server (GET, optional Basic auth).
fn webdav_get(
    url: &str,
    user: &Option<String>,
    password: &Option<String>,
) -> Result<Vec<u8>, String> {
    let url = auris_core::check_fetch_url(url).map_err(|e| e.to_string())?;
    let mut req = reqwest::blocking::Client::builder()
        .timeout(std::time::Duration::from_secs(60))
        .redirect(auris_sources::redirect_policy())
        .build()
        .map_err(|e| e.to_string())?
        .get(url);
    if let (Some(u), Some(p)) = (user, password) {
        req = req.basic_auth(u, Some(p));
    }
    let r = req.send().map_err(|e| auris_sources::get_error(url, e))?;
    if !r.status().is_success() {
        return Err(format!(
            "GET {} -> {}",
            auris_core::public_link(url),
            r.status()
        ));
    }
    r.bytes()
        .map(|b| b.to_vec())
        .map_err(|e| auris_sources::get_error(url, e))
}

/// `POST /api/settings/backup/webdav` — pushes the backup to a WebDAV folder.
/// Body: `{url: "https://dav.example.com/auris", name?, user?, password?}`.
pub(super) async fn post_backup_webdav(
    State(s): State<AppState>,
    Json(b): Json<WebdavBody>,
) -> ApiResult<Json<serde_json::Value>> {
    if b.url.trim().is_empty() {
        return Err(AurisError::other("url WebDAV vide").into());
    }
    let bytes = build_backup_zip(&s)?;
    let len = bytes.len();
    let name = b.name.unwrap_or_else(|| {
        format!(
            "auris-backup-{}.zip",
            chrono::Utc::now().format("%Y%m%d-%H%M%S")
        )
    });
    let url = format!("{}/{}", b.url.trim_end_matches('/'), name);
    let (user, password) = (b.user.clone(), b.password.clone());
    let pushed = url.clone();
    tokio::task::spawn_blocking(move || webdav_put(&url, bytes, &user, &password))
        .await
        .map_err(|e| AurisError::other(format!("join webdav: {e}")))?
        .map_err(AurisError::other)?;
    Ok(Json(serde_json::json!({"pushed": pushed, "bytes": len})))
}

/// `POST /api/settings/restore/webdav` — downloads a ZIP from WebDAV and restores it.
/// Body: `{url: "https://dav.example.com/auris/auris-backup-xxx.zip", user?, password?}`.
pub(super) async fn post_restore_webdav(
    State(s): State<AppState>,
    Json(b): Json<WebdavBody>,
) -> ApiResult<Json<serde_json::Value>> {
    if b.url.trim().is_empty() {
        return Err(AurisError::other("url WebDAV vide").into());
    }
    let (user, password) = (b.user.clone(), b.password.clone());
    let url = b.url.clone();
    let bytes = tokio::task::spawn_blocking(move || webdav_get(&url, &user, &password))
        .await
        .map_err(|e| AurisError::other(format!("join webdav: {e}")))?
        .map_err(AurisError::other)?;
    restore_from_zip(&s, &bytes)
}
