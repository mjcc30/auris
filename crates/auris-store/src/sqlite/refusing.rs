//! For the tests: a disk that lets SQLite read, and refuses the locks it needs to
//! write, as an SMB share does. Every folder named `REFUSES` is on it.

use std::ffi::{CStr, c_int};
use std::path::{Path, PathBuf};
use std::ptr::{null, null_mut};
use std::sync::{Once, OnceLock};

use rusqlite::ffi;

const REFUSES: &str = "refuses-locks";

type OpenFile = unsafe extern "C" fn(
    *mut ffi::sqlite3_vfs,
    ffi::sqlite3_filename,
    *mut ffi::sqlite3_file,
    c_int,
    *mut c_int,
) -> c_int;

static SYSTEM: OnceLock<ffi::sqlite3_io_methods> = OnceLock::new();
static REFUSING: OnceLock<ffi::sqlite3_io_methods> = OnceLock::new();
static OPEN: OnceLock<OpenFile> = OnceLock::new();

/// A folder in `dir` on that disk. The files opened without locks are not
/// concerned: they name another VFS.
pub(crate) fn folder(dir: &Path) -> PathBuf {
    static ONCE: Once = Once::new();
    // SAFETY: the copy of the system's VFS lives as long as the program, and its
    // functions find in it all they had in the first one
    ONCE.call_once(|| unsafe {
        let mut vfs = *ffi::sqlite3_vfs_find(null());
        OPEN.get_or_init(|| vfs.xOpen.unwrap());
        vfs.xOpen = Some(open);
        vfs.zName = c"refusing".as_ptr();
        vfs.pNext = null_mut();
        let vfs = Box::leak(Box::new(vfs));
        assert_eq!(ffi::sqlite3_vfs_register(vfs, 1), ffi::SQLITE_OK);
    });
    dir.join(REFUSES)
}

unsafe extern "C" fn open(
    vfs: *mut ffi::sqlite3_vfs,
    name: ffi::sqlite3_filename,
    file: *mut ffi::sqlite3_file,
    flags: c_int,
    out: *mut c_int,
) -> c_int {
    // SAFETY: what SQLite gives goes on as it is; `file` is filled once opened,
    // and a name ends with a 0
    unsafe {
        let done = OPEN.get().unwrap()(vfs, name, file, flags, out);
        // the other files have functions of their own, and no lock
        let locks = flags & ffi::SQLITE_OPEN_MAIN_DB != 0;
        let refuses = || CStr::from_ptr(name).to_string_lossy().contains(REFUSES);
        if done == ffi::SQLITE_OK && locks && refuses() {
            let system = SYSTEM.get_or_init(|| *(*file).pMethods);
            (*file).pMethods = REFUSING.get_or_init(|| ffi::sqlite3_io_methods {
                xLock: Some(lock),
                ..*system
            });
        }
        done
    }
}

unsafe extern "C" fn lock(file: *mut ffi::sqlite3_file, level: c_int) -> c_int {
    if level > ffi::SQLITE_LOCK_SHARED {
        return ffi::SQLITE_BUSY;
    }
    // SAFETY: the call of SQLite, as it is
    unsafe { SYSTEM.get().unwrap().xLock.unwrap()(file, level) }
}
