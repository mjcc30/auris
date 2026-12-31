//! Read-only folder browsing of the host machine (#151): the "Parcourir…"
//! button of the "Add a source" modal lists directories through
//! `GET /api/fs/browse?path=<dir>` — roots are the existing Windows drive
//! letters, or `/` on Unix. Listing is read-only and capped at
//! [`MAX_DIRS`] entries per call.

use std::path::{Path, PathBuf};

use axum::{
    Json, Router,
    extract::{Query, State},
    routing::get,
};
use serde::{Deserialize, Serialize};

use crate::{ApiResult, AppState};

pub(crate) fn router() -> Router<AppState> {
    Router::new().route("/api/fs/browse", get(get_fs_browse)) // #151 host folder picker
}

/// Maximum number of sub-directories returned by one call (#151).
pub const MAX_DIRS: usize = 500;

#[derive(Deserialize)]
pub struct FsBrowseQuery {
    pub path: Option<String>,
}

#[derive(Serialize)]
pub struct FsDir {
    pub name: String,
    pub path: String,
}

#[derive(Serialize)]
pub struct FsBrowse {
    pub path: String,
    pub parent: Option<String>,
    pub dirs: Vec<FsDir>,
    pub truncated: bool,
}

/// Roots offered when no path is given: existing Windows drive letters,
/// or `/` on Unix.
fn roots() -> Vec<PathBuf> {
    #[cfg(windows)]
    {
        (b'A'..=b'Z')
            .map(|l| PathBuf::from(format!("{}:\\", l as char)))
            .filter(|p| p.is_dir())
            .collect()
    }
    #[cfg(not(windows))]
    {
        vec![PathBuf::from("/")]
    }
}

/// Pure listing logic: sub-directories of `path` (canonicalized), sorted
/// case-insensitively, capped at [`MAX_DIRS`] with a `truncated` flag.
/// Errors on anything that is not a readable directory.
pub fn list_dirs(path: &Path) -> Result<FsBrowse, String> {
    if !path.is_dir() {
        return Err(format!("not a directory: {}", path.display()));
    }
    let canon = path
        .canonicalize()
        .map_err(|e| format!("{}: {e}", path.display()))?;
    let read = std::fs::read_dir(&canon).map_err(|e| format!("{}: {e}", canon.display()))?;
    let mut dirs = Vec::new();
    for entry in read {
        let entry = entry.map_err(|e| format!("{}: {e}", canon.display()))?;
        let p = entry.path();
        if auris_sources::entry_is_dir(&entry) {
            dirs.push(FsDir {
                name: entry.file_name().to_string_lossy().into_owned(),
                path: p.to_string_lossy().into_owned(),
            });
        }
    }
    dirs.sort_by_key(|a| a.name.to_lowercase());
    let truncated = dirs.len() > MAX_DIRS;
    dirs.truncate(MAX_DIRS);
    Ok(FsBrowse {
        path: canon.to_string_lossy().into_owned(),
        parent: canon.parent().map(|p| p.to_string_lossy().into_owned()),
        dirs,
        truncated,
    })
}

/// `GET /api/fs/browse?path=<dir>` — an empty/absent path lists the roots.
pub async fn get_fs_browse(
    State(_s): State<AppState>,
    Query(q): Query<FsBrowseQuery>,
) -> ApiResult<Json<FsBrowse>> {
    let raw = q.path.unwrap_or_default();
    let out = if raw.trim().is_empty() {
        FsBrowse {
            path: String::new(),
            parent: None,
            dirs: crate::offload_io(|| Ok(roots()))
                .await?
                .into_iter()
                .map(|p| {
                    let s = p.to_string_lossy().into_owned();
                    FsDir {
                        name: s.clone(),
                        path: s,
                    }
                })
                .collect(),
            truncated: false,
        }
    } else {
        let pb = PathBuf::from(raw.trim());
        crate::offload_io(move || {
            let dir = pb.clone();
            auris_sources::on_folder(&pb, move || list_dirs(&dir))?
                .map_err(auris_core::AurisError::other)
        })
        .await?
    };
    Ok(Json(out))
}

#[cfg(test)]
mod tests;
