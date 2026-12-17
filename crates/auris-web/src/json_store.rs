//! JSON files of the data directory (#600): written atomically, and a file
//! that could not be loaded is never written over.

use std::fs;
use std::io::ErrorKind;
use std::path::{Path, PathBuf};

use serde::{Serialize, de::DeserializeOwned};

use auris_core::{AurisError, Result};

fn failed(path: &Path, e: impl std::fmt::Display) -> AurisError {
    AurisError::other(format!("{}: {e}", path.display()))
}

/// Reads `path`; a missing file gives the default value. A file that does not
/// parse is renamed to `*.corrupt` and gives the default too. On an error the
/// file is still in place: the caller must not save over it.
pub(crate) fn load<T: DeserializeOwned + Default>(path: &Path) -> Result<T> {
    let report = |e: std::io::Error| {
        tracing::error!("{} illisible, non modifié: {e}", path.display());
        failed(path, e)
    };
    let bytes = match fs::read(path) {
        Ok(b) => b,
        Err(e) if e.kind() == ErrorKind::NotFound => return Ok(T::default()),
        Err(e) => return Err(report(e)),
    };
    match serde_json::from_slice(&bytes) {
        Ok(v) => Ok(v),
        Err(why) => {
            let kept = free_corrupt_path(path);
            match fs::rename(path, &kept) {
                Ok(()) => tracing::warn!(
                    "{} invalide ({why}), conservé sous {}",
                    path.display(),
                    kept.display()
                ),
                // a concurrent load already moved it
                Err(e) if e.kind() == ErrorKind::NotFound => {}
                Err(e) => return Err(report(e)),
            }
            Ok(T::default())
        }
    }
}

/// `<path>.corrupt`, numbered so that an earlier copy is not replaced.
fn free_corrupt_path(path: &Path) -> PathBuf {
    let mut base = path.as_os_str().to_owned();
    base.push(".corrupt");
    let mut candidate = PathBuf::from(&base);
    let mut n = 0;
    while candidate.exists() {
        n += 1;
        let mut next = base.clone();
        next.push(format!(".{n}"));
        candidate = next.into();
    }
    candidate
}

/// Writes `value` to `path`; an interrupted write leaves the old file intact.
pub(crate) fn save<T: Serialize + ?Sized>(path: &Path, value: &T) -> Result<()> {
    let bytes = serde_json::to_vec_pretty(value).map_err(|e| failed(path, e))?;
    auris_core::write_atomic(path, &bytes).map_err(|e| failed(path, e))
}
