//! Test helper: a folder that stops answering, like a NAS switched off (#1011).

use std::path::{Path, PathBuf};
use std::sync::{Condvar, Mutex};

use auris_core::MutexExt;

static FROZEN: Mutex<Vec<PathBuf>> = Mutex::new(Vec::new());
static THAWED: Condvar = Condvar::new();

/// The folder answers again when this is dropped.
pub(crate) struct Frozen(PathBuf);

pub(crate) fn freeze(path: &Path) -> Frozen {
    FROZEN.lock_or_recover().push(path.to_path_buf());
    Frozen(path.to_path_buf())
}

impl Drop for Frozen {
    fn drop(&mut self) {
        FROZEN.lock_or_recover().retain(|path| *path != self.0);
        THAWED.notify_all();
    }
}

/// Called where the code uses the disk: waits as long as `path` is frozen.
pub(crate) fn touch(path: &Path) {
    let frozen = FROZEN.lock_or_recover();
    let still = |frozen: &mut Vec<PathBuf>| frozen.iter().any(|p| p == path);
    drop(THAWED.wait_while(frozen, still));
}
