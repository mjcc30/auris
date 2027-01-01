//! The files of the library in the data folder, whichever database has them.

use std::fs::{File, TryLockError};
use std::io::ErrorKind;
use std::path::Path;
use std::time::Duration;

use crate::{DATA_DIRS, Result, StoreError};

pub(crate) const SQLITE: &str = "library.sqlite";
/// Of an open `SQLITE`: what was written last, and the memory the connections share.
pub(crate) const SQLITE_LOG: [&str; 2] = ["library.sqlite-wal", "library.sqlite-shm"];
pub(crate) const LOCK: &str = "library.lock";
/// Folder of a conversion that has not ended.
pub(crate) const WORK_DIR: &str = "library-convert";

/// For a factory reset on sled: nothing of these is open.
pub(crate) fn remove_all(data_dir: &Path) -> Result<()> {
    remove_old(data_dir)?;
    let names = SQLITE_LOG.iter().chain([&SQLITE, &LOCK]);
    names.copied().try_for_each(|n| remove(&data_dir.join(n)))
}

/// What sled has, and what is left of a conversion.
pub(crate) fn remove_old(data_dir: &Path) -> Result<()> {
    let names = DATA_DIRS.iter().chain([&WORK_DIR]);
    names.copied().try_for_each(|n| remove(&data_dir.join(n)))
}

/// Removes a file or a folder, if it is there.
pub(crate) fn remove(path: &Path) -> Result<()> {
    let removed = match path.is_dir() {
        true => std::fs::remove_dir_all(path),
        false => std::fs::remove_file(path),
    };
    match removed {
        Err(e) if e.kind() != ErrorKind::NotFound => Err(file_error(path, &e)),
        _ => Ok(()),
    }
}

/// sled releases its files a moment after the last handle is dropped, and on
/// Windows an antivirus can hold a new file.
pub(crate) fn retry<T, E>(
    mut f: impl FnMut() -> std::result::Result<T, E>,
) -> std::result::Result<T, E> {
    for _ in 0..100 {
        if let Ok(v) = f() {
            return Ok(v);
        }
        std::thread::sleep(Duration::from_millis(50));
    }
    f()
}

pub(crate) struct Lock {
    pub(crate) file: File,
    /// `false` if the disk has no locks: nothing keeps another Auris away.
    pub(crate) held: bool,
}

impl Drop for Lock {
    fn drop(&mut self) {
        // closing is not enough: on Linux a program being started has a copy of
        // the file for a moment, and the copy keeps the lock
        let _ = self.file.unlock();
    }
}

/// Keeps another Auris away from what `path` stands for: `LOCK` for SQLite, which
/// lets two programs open the same file, and the file `db` for sled.
pub(crate) fn lock(path: &Path) -> Result<Lock> {
    let file = File::options()
        .create(true)
        .truncate(false)
        .read(true)
        .write(true)
        .open(path)
        .map_err(|e| file_error(path, &e))?;
    let held = match file.try_lock() {
        Ok(()) => true,
        Err(e) if taken(&e) => {
            let message = format!("another Auris has {}", path.display());
            return Err(StoreError::Busy(message));
        }
        // some network folders have no locks
        Err(e) => {
            tracing::warn!("library: {} not locked: {e}", path.display());
            false
        }
    };
    Ok(Lock { file, held })
}

/// Linux says "permission denied" of a lock that another has on an SMB share.
fn taken(e: &TryLockError) -> bool {
    match e {
        TryLockError::WouldBlock => true,
        TryLockError::Error(e) => e.kind() == ErrorKind::PermissionDenied,
    }
}

pub(crate) fn file_error(path: &Path, e: &std::io::Error) -> StoreError {
    let message = format!("{}: {e}", path.display());
    match e.kind() {
        ErrorKind::StorageFull => StoreError::DiskFull(message),
        ErrorKind::PermissionDenied | ErrorKind::ReadOnlyFilesystem => {
            StoreError::ReadOnly(message)
        }
        _ => StoreError::Io(message),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_lock_that_another_has_is_not_a_disk_without_locks() {
        let error = |kind: ErrorKind| TryLockError::Error(kind.into());
        assert!(taken(&TryLockError::WouldBlock));
        assert!(taken(&error(ErrorKind::PermissionDenied)), "an SMB share");
        assert!(!taken(&error(ErrorKind::Unsupported)));
    }

    #[test]
    fn a_folder_that_refuses_a_file_says_why() {
        let error = |kind: ErrorKind| file_error(Path::new("library.lock"), &kind.into());
        assert!(matches!(
            error(ErrorKind::StorageFull),
            StoreError::DiskFull(_)
        ));
        assert!(matches!(
            error(ErrorKind::PermissionDenied),
            StoreError::ReadOnly(_)
        ));
        let other = error(ErrorKind::NotFound);
        assert!(matches!(other, StoreError::Io(m) if m.starts_with("library.lock: ")));
    }
}
