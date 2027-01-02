//! sled on a nearly full disk (#956).
//!
//! sled 0.34 does not survive a full disk: once one of its own writes fails, it
//! saves nothing more and blocks its readers, and a start that cannot write its
//! snapshot leaves half of one, which every later start takes for the newest.
//! So a change is refused while there is still room for what sled does on its own
//! afterwards.

use std::io::ErrorKind;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, Once, mpsc};
use std::time::Duration;

use auris_core::{MutexExt, contain};

use super::blobs::Blobs;
use super::snapshot::set_aside_damaged;
use super::{error, io_error};
use crate::{Result, StoreError};

/// Free space under which the library refuses to change.
pub(super) const MIN_FREE_BYTES: u64 = 64_000_000;
/// Free space under which the log warns that this is coming.
const LOW_FREE_BYTES: u64 = 2 * MIN_FREE_BYTES;

/// Enough for the index; pictures are not in it any more.
const CACHE_BYTES: u64 = 64_000_000;

/// Space kept in the folder of the index for the start on a disk that something
/// else filled: sled does not open without room for its snapshot, about 0.1 MB
/// for 16,000 tracks.
const RESERVE: &str = "reserve";
const RESERVE_BYTES: usize = 2_000_000;

pub(super) fn open_db(path: &Path) -> Result<sled::Db> {
    let config = sled::Config::new().path(path).cache_capacity(CACHE_BYTES);
    open_with(path, || config.open()).map_err(error)
}

fn open_with<T>(path: &Path, open: impl Fn() -> sled::Result<T>) -> sled::Result<T> {
    remove_half_snapshots(path);
    set_aside_damaged(path);
    match open() {
        Err(sled::Error::Io(e))
            if e.kind() == ErrorKind::StorageFull
                && std::fs::remove_file(path.join(RESERVE)).is_ok() =>
        {
            remove_half_snapshots(path);
            open()
        }
        opened => opened,
    }
}

/// What a start leaves when the disk fills up under it. sled reads the snapshot
/// with the highest name, this one included, and calls the index corrupted; the
/// previous snapshot and the index are whole.
fn remove_half_snapshots(path: &Path) {
    for entry in std::fs::read_dir(path).into_iter().flatten().flatten() {
        let name = entry.file_name();
        let name = name.to_string_lossy();
        if name.starts_with("snap.") && name.ends_with(".generating") {
            tracing::warn!("library: unfinished snapshot {name} removed");
            let _ = std::fs::remove_file(entry.path());
        }
    }
}

/// Free bytes of the disk, `None` if unknown.
pub type FreeBytes = Box<dyn Fn() -> Option<u64> + Send + Sync>;

/// Free bytes this user has on the disk of the folder `dir`.
#[cfg(not(windows))]
pub(crate) fn available_bytes(dir: &Path) -> Option<u64> {
    fs2::available_space(dir).ok()
}

/// Free bytes this user has on the disk of the folder `dir`.
///
/// Not `fs2` here: it first asks Windows for the volume of the path, which
/// opens each folder of it. On a busy machine that took 100 ms and more, at
/// every write, while the writes of the other clients waited (#1121).
#[cfg(windows)]
pub(crate) fn available_bytes(dir: &Path) -> Option<u64> {
    use std::os::windows::ffi::OsStrExt;
    use std::ptr::null_mut;

    unsafe extern "system" {
        fn GetDiskFreeSpaceExW(
            folder: *const u16,
            available: *mut u64,
            total: *mut u64,
            free: *mut u64,
        ) -> i32;
    }
    let read = |dir: &Path| {
        let folder: Vec<u16> = dir.as_os_str().encode_wide().chain([0]).collect();
        let mut available = 0;
        // SAFETY: `folder` ends with a 0, `available` outlives the call, and
        // the two other answers may be null
        let done =
            unsafe { GetDiskFreeSpaceExW(folder.as_ptr(), &mut available, null_mut(), null_mut()) };
        (done != 0).then_some(available)
    };
    // a path past 260 characters is only understood in its long form, which
    // `canonicalize` gives
    read(dir).or_else(|| read(&dir.canonicalize().ok()?))
}

/// An error if the disk has less than `needed` free bytes, `None` if unknown.
pub(crate) fn room(free: Option<u64>, needed: u64) -> Result<()> {
    match free {
        Some(free) if free < needed => Err(StoreError::DiskFull(format!(
            "{} MB free on the disk, {} MB needed: free some space",
            free / 1_000_000,
            needed / 1_000_000
        ))),
        _ => Ok(()),
    }
}

/// How much room is left, from the best to the worst.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
enum Room {
    Enough,
    Low,
    Full,
}

fn room_in(free: u64) -> Room {
    match free {
        f if f < MIN_FREE_BYTES => Room::Full,
        f if f < LOW_FREE_BYTES => Room::Low,
        _ => Room::Enough,
    }
}

/// What to log when the room goes to `now`: each step down once, until there is
/// enough again. `told` is the worst one logged since then.
fn news(told: &mut Room, now: Room) -> Option<Room> {
    let tell = now > *told || (now == Room::Enough && *told != Room::Enough);
    if tell {
        *told = now;
    }
    tell.then_some(now)
}

/// The disk of the index, and its free space.
pub(super) struct Disk {
    dir: PathBuf,
    free: FreeBytes,
    told: Mutex<Room>,
    unknown: Once,
}

impl Disk {
    /// `dir` is the folder of the index.
    pub(super) fn new(dir: &Path, free: FreeBytes) -> Self {
        Disk {
            dir: dir.to_path_buf(),
            free,
            told: Mutex::new(Room::Enough),
            unknown: Once::new(),
        }
    }

    /// An error if the disk has no room for a change, or less than `needed`.
    pub(super) fn check(&self, needed: u64) -> Result<()> {
        let Some(free) = (self.free)() else {
            self.unknown.call_once(|| {
                tracing::warn!("library: free disk space unknown, a full disk will not be seen");
            });
            return Ok(());
        };
        let (space, mb) = (room_in(free), free / 1_000_000);
        let min = MIN_FREE_BYTES / 1_000_000;
        match news(&mut self.told.lock_or_recover(), space) {
            Some(Room::Full) => tracing::warn!(
                "library: disk almost full, {mb} MB free: changes are refused under {min} MB, \
                 browsing and playback go on"
            ),
            Some(Room::Low) => tracing::warn!(
                "library: {mb} MB free on the disk, changes will be refused under {min} MB"
            ),
            Some(Room::Enough) => tracing::info!("library: {mb} MB free, enough room again"),
            None => {}
        }
        if space == Room::Full {
            return Err(StoreError::DiskFull(format!(
                "Disk almost full: {mb} MB free, {min} MB needed to change the library. \
                 Free some space and try again."
            )));
        }
        room(Some(free), needed)
    }

    /// Keeps `RESERVE` for a later start, if there is plenty of room.
    pub(super) fn keep_reserve(&self) {
        let file = self.dir.join(RESERVE);
        if (self.free)().is_some_and(|f| room_in(f) == Room::Enough) && !file.exists() {
            // only a comfort: without it, a start on a full disk fails
            let _ = std::fs::write(file, vec![0xA5; RESERVE_BYTES]);
        }
    }
}

/// Puts the whole index of a tree on disk. `flush` of sled alone does not
/// survive a power cut on Linux: sled 0.34 only calls `sync_file_range` there.
/// It also never returns once a full disk has stopped sled's own thread, hence
/// the limit.
pub(super) fn flush(tree: &sled::Tree, blobs: &Arc<Blobs>, limit: Duration) -> Result<()> {
    let (tree, blobs) = (tree.clone(), blobs.clone());
    within(limit, move || {
        tree.flush().map_err(error)?;
        blobs.sync().map(drop).map_err(|e| io_error(&e))
    })
}

/// Runs `f` in a thread, left behind if it takes longer than `limit`.
pub(super) fn within(
    limit: Duration,
    f: impl FnOnce() -> Result<()> + Send + 'static,
) -> Result<()> {
    let (done, result) = mpsc::channel();
    std::thread::spawn(move || {
        let ended = contain(f).unwrap_or_else(|e| Err(StoreError::Io(e.to_string())));
        done.send(ended)
    });
    result.recv_timeout(limit).unwrap_or_else(|_| {
        Err(StoreError::Io(format!(
            "the disk did not answer in {} s, is it full?",
            limit.as_secs()
        )))
    })
}

#[cfg(test)]
#[path = "disk_tests.rs"]
mod tests;
