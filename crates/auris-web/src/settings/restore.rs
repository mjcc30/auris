//! Restore of a backup (#40, #1165), uploaded or fetched from WebDAV.
//!
//! `config.toml` and the library are two files, which no transaction covers. So
//! the whole backup is first written to [`PENDING_RESTORE`], and removed when both
//! are done: a start that finds it does the restore again.

use std::io::Read;
use std::sync::Mutex;

use axum::{Json, body::Bytes, extract::State};

use auris_core::{AurisError, MutexExt, Result, RwLockExt, Settings, read_zip};
use auris_library::{PENDING_RESTORE, UserBackup, remove_pending};

use super::backup::WebdavBody;
use crate::{ApiResult, AppState};

/// Largest accepted backup: about 80,000 tracks named by the user data.
pub(super) const MAX_BACKUP: usize = 64 * 1024 * 1024;

/// Validates and atomically restores `config.toml`, aborting if `.bak` fails (#702).
/// `true` when the restored file switches MPD off by its port.
fn restore_config_file(s: &AppState, data: &[u8]) -> Result<bool> {
    if let Some(sink) = &s.config_restore_sink {
        return sink(data).map_err(|e| AurisError::other(format!("config.toml invalide: {e}")));
    }
    let text = std::str::from_utf8(data)
        .map_err(|e| AurisError::other(format!("config.toml invalide (UTF-8): {e}")))?;
    if text.trim().is_empty() {
        return Err(AurisError::other("config.toml invalide: fichier vide"));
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

/// Puts back the `config.toml` there was before a restore that failed.
fn undo_config(s: &AppState, before: Option<Vec<u8>>) -> Result<()> {
    match before {
        Some(before) => restore_config_file(s, &before).map(drop),
        None => Ok(std::fs::remove_file(s.data_dir.join("config.toml"))?),
    }
}

/// Restores a backup: all of it, or nothing. Blocks.
fn restore_from_zip(s: &AppState, bytes: &[u8]) -> Result<serde_json::Value> {
    static ONE_AT_A_TIME: Mutex<()> = Mutex::new(());
    let _one = ONE_AT_A_TIME.lock_or_recover();

    // everything is read and checked before anything is written
    let files = read_zip(bytes).map_err(|e| AurisError::other(format!("zip illisible: {e}")))?;
    let backup = UserBackup::read(&files)?;
    let file = |name: &str| files.iter().find(|(n, _)| n == name).map(|(_, data)| data);
    let settings: Option<Settings> = file("data/settings.json")
        .map(|data| serde_json::from_slice(data))
        .transpose()
        .map_err(|e| AurisError::other(format!("backup damaged, data/settings.json: {e}")))?;
    let config = file("config.toml");

    let pending = s.data_dir.join(PENDING_RESTORE);
    auris_core::write_atomic(&pending, bytes)?;
    let written = write(s, config, || s.library.restore_user_data(backup));
    // kept only when half of the restore is there and could not be undone
    if !matches!(written, Err(Failed { half: true, .. })) {
        remove_pending(&pending);
    }
    let (mpd_off_by_port, done) = written.map_err(|failed| failed.why)?;

    let mut restored = serde_json::to_value(&done.restored).unwrap_or_default();
    let mut current = s.settings.write_or_recover();
    if let Some(new) = settings {
        // in memory: the next PUT /api/settings writes them to config.toml
        s.sources
            .set_stream_order(new.sources.effective_stream_order());
        *current = new;
        restored["settings"] = true.into();
    }
    // a backup made before the switch holds `mpd_port = 0` and no setting for it
    current.network.mpd_server &= !mpd_off_by_port;
    let mpd_server = current.network.mpd_server;
    drop(current);
    s.apply_mpd(mpd_server);
    Ok(serde_json::json!({
        "files": files.len(),
        "restored": restored,
        "config_restored": config.is_some(),
        "entries": done.entries,
        "message": done.message,
    }))
}

struct Failed {
    why: AurisError,
    /// `config.toml` is the one of the backup, the library is not.
    half: bool,
}

/// Writes `config.toml`, then the user data. The first is undone if the second
/// is refused.
fn write<T>(
    s: &AppState,
    config: Option<&Vec<u8>>,
    user_data: impl FnOnce() -> Result<T>,
) -> std::result::Result<(bool, T), Failed> {
    let nothing_done = |why: AurisError| Failed { why, half: false };
    let mut before = None;
    let mut mpd_off_by_port = false;
    if let Some(config) = config {
        before = match std::fs::read(s.data_dir.join("config.toml")) {
            Ok(before) => Some(before),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => None,
            Err(e) => return Err(nothing_done(e.into())),
        };
        mpd_off_by_port = restore_config_file(s, config).map_err(nothing_done)?;
    }
    match user_data() {
        Ok(done) => Ok((mpd_off_by_port, done)),
        Err(why) if config.is_none() => Err(nothing_done(why)),
        Err(why) => {
            let undone = undo_config(s, before);
            if let Err(e) = &undone {
                tracing::error!("restore: config.toml not put back, done at the next start: {e}");
            }
            Err(Failed {
                why,
                half: undone.is_err(),
            })
        }
    }
}

/// `POST /api/settings/restore` — body = the backup ZIP (application/zip).
pub(super) async fn post_restore(
    State(s): State<AppState>,
    body: Bytes,
) -> ApiResult<Json<serde_json::Value>> {
    if body.is_empty() {
        return Err(AurisError::other("corps vide (ZIP de sauvegarde attendu)").into());
    }
    let done = auris_sources::blocking(move || restore_from_zip(&s, &body)).await??;
    Ok(Json(done))
}

/// Fetches a file from a WebDAV server (GET, optional Basic auth).
fn webdav_get(
    url: &str,
    user: &Option<String>,
    password: &Option<String>,
) -> std::result::Result<Vec<u8>, String> {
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
    let link = auris_core::public_link(url);
    if !r.status().is_success() {
        return Err(format!("GET {link} -> {}", r.status()));
    }
    let mut bytes = Vec::new();
    r.take(MAX_BACKUP as u64 + 1)
        .read_to_end(&mut bytes)
        // not `{e}`: it can quote the address, with its secrets
        .map_err(|e| format!("GET {link}: {}", e.kind()))?;
    if bytes.len() > MAX_BACKUP {
        let limit = MAX_BACKUP / (1024 * 1024);
        return Err(format!("backup too large: the limit is {limit} MiB"));
    }
    Ok(bytes)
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
    let done = auris_sources::blocking(move || {
        let bytes = webdav_get(&b.url, &b.user, &b.password).map_err(AurisError::other)?;
        restore_from_zip(&s, &bytes)
    });
    Ok(Json(done.await??))
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;

    use super::*;

    #[test]
    fn a_library_that_refuses_puts_the_config_back_1165() {
        let dir = std::env::temp_dir().join(format!("auris-undo-{}", std::process::id()));
        let sources = Arc::new(auris_sources::SourcesManager::new(vec![]).unwrap());
        let library = auris_library::Library::open(&dir.join("db"), sources.clone()).unwrap();
        let state = AppState::new(
            auris_player::PlayerEngine::start(sources.clone(), None, 80, false),
            Arc::new(library),
            sources,
            Arc::new(auris_updater::Updater::new(Default::default())),
            dir.clone(),
        );
        let path = dir.join("config.toml");
        for before in [None, Some(b"port = 3000\n".to_vec())] {
            if let Some(before) = &before {
                std::fs::write(&path, before).unwrap();
            }
            let new = b"port = 4000\n".to_vec();
            let refused = write(&state, Some(&new), || {
                assert_eq!(std::fs::read(&path).unwrap(), new);
                Err::<(), _>(AurisError::DiskFull("full".into()))
            });
            let failed = refused.unwrap_err();
            assert!(matches!(failed.why, AurisError::DiskFull(_)) && !failed.half);
            assert_eq!(std::fs::read(&path).ok(), before);
        }
        drop(state);
        let _ = std::fs::remove_dir_all(&dir);
    }
}
