//! A damaged snapshot of the index (#1160).
//!
//! sled 0.34 opens the snapshot with the highest name and gives up if it is
//! damaged. Without it, sled reads its whole log again, from the previous
//! snapshot if one is left, and finds the same content.

use std::path::{Path, PathBuf};

use auris_core::zip::crc32;

/// Renames the damaged snapshots that sled would open. Never deletes one, and
/// never touches a healthy one: it saves the index when the `db` file is the
/// damaged one.
pub(crate) fn set_aside_damaged(dir: &Path) {
    while let Some(snapshot) = newest(dir) {
        // one that cannot be read or renamed is left to sled, as before
        if !std::fs::read(&snapshot).is_ok_and(|bytes| !is_whole(&bytes)) {
            return;
        }
        let name = snapshot.file_name().unwrap_or_default().to_string_lossy();
        let aside = (1..)
            .map(|n| dir.join(format!("damaged-{n}-{name}")))
            .find(|path| !path.exists())
            .expect("a free name");
        if let Err(e) = std::fs::rename(&snapshot, &aside) {
            tracing::warn!("library: damaged snapshot {name} not set aside: {e}");
            return;
        }
        tracing::warn!(
            "library: damaged snapshot {name} set aside as {}, the index is read without it",
            aside.display()
        );
    }
}

/// The snapshot that sled opens: `read_snapshot` takes the last name.
fn newest(dir: &Path) -> Option<PathBuf> {
    let entries = std::fs::read_dir(dir).ok()?.flatten();
    entries
        .filter(|e| e.file_name().to_string_lossy().starts_with("snap."))
        .map(|e| e.path())
        .max()
}

/// The check of `read_snapshot` in sled 0.34.7: the content, its length on 8
/// bytes, then the CRC32 of the content, little-endian.
fn is_whole(bytes: &[u8]) -> bool {
    let Some((rest, crc)) = bytes.split_last_chunk::<4>() else {
        return false;
    };
    let Some((content, _length)) = rest.split_last_chunk::<8>() else {
        return false;
    };
    !content.is_empty() && crc32(content) == u32::from_le_bytes(*crc)
}

#[cfg(test)]
#[path = "snapshot_tests.rs"]
mod tests;
