//! Config backup (#40): ZIP download, WebDAV push. See `restore` for the way back.

use axum::{Json, extract::State, response::Response};
use serde::Deserialize;

use auris_core::{AurisError, Result, RwLockExt, ZipWriter};

use crate::{ApiResult, AppState, export_routes::zip_response};

#[derive(Deserialize)]
pub(super) struct WebdavBody {
    /// WebDAV base URL (backup) or full file URL (restore).
    pub(super) url: String,
    /// File name for the WebDAV upload (default: `auris-backup-<ts>.zip`).
    #[serde(default)]
    name: Option<String>,
    #[serde(default)]
    pub(super) user: Option<String>,
    #[serde(default)]
    pub(super) password: Option<String>,
}

/// Builds the backup ZIP: manifest + config.toml + user data
/// (favorites, pins, playlists, history, skips, shares, queue, ratings and
/// bookmarks of the apps, chosen matches, records of what they name) + settings.
/// The rest of the library index is NOT included: it is rebuilt by a scan.
/// Blocks.
fn build_backup_zip(s: &AppState) -> Result<Vec<u8>> {
    let mut z = ZipWriter::new();
    let manifest = serde_json::json!({
        "app": "auris",
        "version": env!("CARGO_PKG_VERSION"),
        "created_at": chrono::Utc::now().timestamp(),
        "includes": ["config.toml", "favorites", "pins", "playlists", "history", "skips", "shares", "app_queue", "ratings", "bookmarks", "match_choices", "records", "settings"],
    });
    z.add_file("manifest.json", manifest.to_string().as_bytes());
    if let Ok(cfg) = std::fs::read(s.data_dir.join("config.toml")) {
        z.add_file("config.toml", &cfg);
    }
    for (name, data) in s.library.user_backup()? {
        z.add_file(name, &data);
    }
    let settings = s.settings.read_or_recover().clone();
    z.add_file("data/settings.json", &serde_json::to_vec(&settings)?);
    Ok(z.finish())
}

/// `GET /api/settings/backup` — downloadable ZIP of config + data.
pub(super) async fn get_backup(State(s): State<AppState>) -> ApiResult<Response> {
    let bytes = auris_sources::blocking(move || build_backup_zip(&s)).await??;
    let ts = chrono::Utc::now().format("%Y%m%d-%H%M%S");
    Ok(zip_response(bytes, &format!("auris-backup-{ts}.zip")))
}

/// Sends a ZIP to a WebDAV server (PUT, optional Basic auth).
fn webdav_put(
    url: &str,
    bytes: Vec<u8>,
    user: &Option<String>,
    password: &Option<String>,
) -> std::result::Result<(), String> {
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

/// `POST /api/settings/backup/webdav` — pushes the backup to a WebDAV folder.
/// Body: `{url: "https://dav.example.com/auris", name?, user?, password?}`.
pub(super) async fn post_backup_webdav(
    State(s): State<AppState>,
    Json(b): Json<WebdavBody>,
) -> ApiResult<Json<serde_json::Value>> {
    if b.url.trim().is_empty() {
        return Err(AurisError::other("url WebDAV vide").into());
    }
    let name = b.name.unwrap_or_else(|| {
        format!(
            "auris-backup-{}.zip",
            chrono::Utc::now().format("%Y%m%d-%H%M%S")
        )
    });
    let url = format!("{}/{}", b.url.trim_end_matches('/'), name);
    let pushed = url.clone();
    let len = auris_sources::blocking(move || {
        let bytes = build_backup_zip(&s)?;
        let len = bytes.len();
        webdav_put(&url, bytes, &b.user, &b.password).map_err(AurisError::other)?;
        Ok::<_, AurisError>(len)
    })
    .await??;
    Ok(Json(serde_json::json!({"pushed": pushed, "bytes": len})))
}
