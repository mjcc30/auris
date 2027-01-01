//! The index on a nearly full disk (#956).
//!
//! sled 0.34 does not survive a full disk: once one of its own writes fails, it
//! saves nothing more and blocks its readers, and a start that cannot write its
//! snapshot leaves half of one, which every later start takes for the newest.
//! So the rest of the crate writes through `Index` and `Tree`, which refuse a
//! write while there is still room for what sled does on its own afterwards.

use std::collections::BTreeMap;
use std::io::{Error, ErrorKind};
use std::ops::Deref;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, Once};
use std::time::Duration;

use auris_core::{MutexExt, Result};
use sled::transaction::{TransactionError, Transactional};
use sled::{Batch, IVec};

use crate::blobs::Blobs;
use crate::covers::{flush, within};
use crate::se;
use crate::snapshot::set_aside_damaged;

/// Time left to the disk to save a change. A scan can keep an SD card busy for
/// seconds: better a late answer than a change refused.
const SAVE_LIMIT: Duration = Duration::from_secs(20);
/// To undo it: in memory only, unless sled no longer answers.
/// shortcut: an undo that ends later than this could replace a newer change,
/// wait for it without a limit if a disk ever does that.
const UNDO_LIMIT: Duration = Duration::from_secs(2);

/// Free space under which the library refuses to change.
pub(crate) const MIN_FREE_BYTES: u64 = 64_000_000;
/// Free space under which the log warns that this is coming.
const LOW_FREE_BYTES: u64 = 2 * MIN_FREE_BYTES;

/// Enough for the index; pictures are not in it any more.
const CACHE_BYTES: u64 = 64_000_000;

/// Space kept in the folder of the index for the start on a disk that something
/// else filled: sled does not open without room for its snapshot, about 0.1 MB
/// for 16,000 tracks.
pub(crate) const RESERVE: &str = "reserve";
const RESERVE_BYTES: usize = 2_000_000;

pub(crate) fn open_db(path: &Path) -> sled::Result<sled::Db> {
    open_with(path, || {
        sled::Config::new()
            .path(path)
            .cache_capacity(CACHE_BYTES)
            .open()
    })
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
pub(crate) type FreeBytes = Box<dyn Fn() -> Option<u64> + Send + Sync>;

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

struct Disk {
    dir: PathBuf,
    blobs: Arc<Blobs>,
    free: FreeBytes,
    told: Mutex<Room>,
    unknown: Once,
}

/// The index, and the free space of its disk.
#[derive(Clone)]
pub(crate) struct Index {
    db: sled::Db,
    disk: Arc<Disk>,
}

impl Index {
    /// `dir` is the folder of `db`.
    pub(crate) fn new(db: sled::Db, dir: &Path, free: FreeBytes) -> Self {
        let disk = Disk {
            dir: dir.to_path_buf(),
            blobs: Arc::new(Blobs::open(dir)),
            free,
            told: Mutex::new(Room::Enough),
            unknown: Once::new(),
        };
        Index {
            db,
            disk: Arc::new(disk),
        }
    }

    pub(crate) fn open_tree(&self, name: &str) -> sled::Result<Tree> {
        Ok(Tree {
            tree: self.db.open_tree(name)?,
            disk: self.disk.clone(),
        })
    }

    pub(crate) fn blobs(&self) -> &Arc<Blobs> {
        &self.disk.blobs
    }

    pub(crate) fn free_bytes(&self) -> Option<u64> {
        (self.disk.free)()
    }

    /// An error if the disk has no room for a write.
    pub(crate) fn check(&self) -> sled::Result<()> {
        self.disk.check()
    }

    /// `Tree::save` for several trees, as one change: all of it or nothing, also
    /// after a crash.
    pub(crate) fn save_all(&self, records: Records) -> Result<()> {
        let (mut trees, mut new, mut old) = (Vec::new(), Vec::new(), Vec::new());
        for (name, records) in records {
            let tree = self.open_tree(name).map_err(se)?;
            let (now, was) = tree.batches(records)?;
            trees.push(tree.tree);
            new.push(now);
            old.push(was);
        }
        self.check().map_err(se)?;
        apply_together(&trees, &new).map_err(se)?;
        // any tree: they share one log
        let tree = self.open_tree(crate::TREE_TRACKS).map_err(se)?;
        tree.confirm(move || apply_together(&trees, &old))
    }

    /// Keeps `RESERVE` for a later start, if there is plenty of room.
    pub(crate) fn keep_reserve(&self) {
        let file = self.disk.dir.join(RESERVE);
        if self
            .free_bytes()
            .is_some_and(|f| room_in(f) == Room::Enough)
            && !file.exists()
        {
            // only a comfort: without it, a start on a full disk fails
            let _ = std::fs::write(file, vec![0xA5; RESERVE_BYTES]);
        }
    }
}

impl Disk {
    fn check(&self) -> sled::Result<()> {
        let Some(free) = (self.free)() else {
            self.unknown.call_once(|| {
                tracing::warn!("library: free disk space unknown, a full disk will not be seen");
            });
            return Ok(());
        };
        let (room, mb) = (room_in(free), free / 1_000_000);
        let min = MIN_FREE_BYTES / 1_000_000;
        match news(&mut self.told.lock_or_recover(), room) {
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
        if room == Room::Full {
            let msg = format!(
                "Disk almost full: {mb} MB free, {min} MB needed to change the library. \
                 Free some space and try again."
            );
            return Err(Error::new(ErrorKind::StorageFull, msg).into());
        }
        Ok(())
    }
}

/// Everything else of sled only reads, or flushes what was accepted.
impl Deref for Index {
    type Target = sled::Db;

    fn deref(&self) -> &sled::Db {
        &self.db
    }
}

/// A tree of the index. A method of `sled::Tree` that writes must be wrapped
/// here before it is used.
pub(crate) struct Tree {
    tree: sled::Tree,
    disk: Arc<Disk>,
}

impl Tree {
    pub(crate) fn insert(
        &self,
        key: impl AsRef<[u8]>,
        value: impl Into<IVec>,
    ) -> sled::Result<Option<IVec>> {
        self.disk.check()?;
        self.tree.insert(key, value)
    }

    pub(crate) fn remove(&self, key: impl AsRef<[u8]>) -> sled::Result<Option<IVec>> {
        self.disk.check()?;
        self.tree.remove(key)
    }

    pub(crate) fn apply_batch(&self, batch: Batch) -> sled::Result<()> {
        self.disk.check()?;
        self.tree.apply_batch(batch)
    }

    /// Writes a change made by the user, and returns once it is on disk: what
    /// Auris confirms must survive a crash (#1160). A record without a value is
    /// removed. All of them or none, in one sync, which also writes what a scan
    /// has pending: a scan never calls this.
    ///
    /// On an error the tree is what it was. For that, the caller holds the lock
    /// of these records (see `waiting`) from their reading to the end.
    pub(crate) fn save<K: AsRef<[u8]>>(
        &self,
        records: impl IntoIterator<Item = (K, Option<Vec<u8>>)>,
    ) -> Result<()> {
        let mut records = records.into_iter().peekable();
        if records.peek().is_none() {
            return Ok(());
        }
        let (new, old) = self.batches(records)?;
        self.apply_batch(new).map_err(se)?;
        let tree = self.tree.clone();
        self.confirm(move || tree.apply_batch(old))
    }

    /// What writes `records`, and what puts back what they replace.
    fn batches<K: AsRef<[u8]>>(
        &self,
        records: impl IntoIterator<Item = (K, Option<Vec<u8>>)>,
    ) -> Result<(Batch, Batch)> {
        let (mut new, mut old) = (Batch::default(), Batch::default());
        for (key, value) in records {
            let key = key.as_ref();
            match self.tree.get(key).map_err(se)? {
                Some(was) => old.insert(key, was),
                None => old.remove(key),
            }
            match value {
                Some(value) => new.insert(key, value),
                None => new.remove(key),
            }
        }
        Ok((new, old))
    }

    /// Returns once what was written is on disk, or calls `undo`.
    fn confirm(&self, undo: impl FnOnce() -> sled::Result<()> + Send + 'static) -> Result<()> {
        waiting(|| {
            flush(&self.tree, &self.disk.blobs, SAVE_LIMIT).inspect_err(|e| {
                tracing::warn!("library: change not saved: {e}");
                // without `check`, and with a limit: sled may be what failed
                if let Err(e) = within(UNDO_LIMIT, move || undo().map_err(se)) {
                    tracing::warn!("library: change not undone: {e}");
                }
            })
        })
    }
}

/// Key, and new value or `None` to remove it.
pub(crate) type Record = (Vec<u8>, Option<Vec<u8>>);
/// What to write in each tree, by its name.
pub(crate) type Records = BTreeMap<&'static str, Vec<Record>>;

/// sled writes a transaction as one batch of its log, whatever its trees: a
/// start after a crash finds it whole, or stops reading before it.
fn apply_together(trees: &[sled::Tree], batches: &[Batch]) -> sled::Result<()> {
    let done = trees.transaction(|trees| {
        for (tree, batch) in trees.iter().zip(batches) {
            tree.apply_batch(batch)?;
        }
        Ok(())
    });
    done.map_err(|e: TransactionError<()>| match e {
        TransactionError::Storage(e) => e,
        TransactionError::Abort(()) => sled::Error::Unsupported("transaction aborted".into()),
    })
}

/// Runs what waits for the disk, or for a lock held meanwhile. The other tasks
/// of the thread go on elsewhere, so a slow disk does not stop the web server.
pub(crate) fn waiting<T>(f: impl FnOnce() -> T) -> T {
    use tokio::runtime::{Handle, RuntimeFlavor};
    match Handle::try_current().map(|h| h.runtime_flavor()) {
        Ok(RuntimeFlavor::MultiThread) => tokio::task::block_in_place(f),
        _ => f(),
    }
}

impl Deref for Tree {
    type Target = sled::Tree;

    fn deref(&self) -> &sled::Tree {
        &self.tree
    }
}

impl IntoIterator for &Tree {
    type Item = sled::Result<(IVec, IVec)>;
    type IntoIter = sled::Iter;

    fn into_iter(self) -> sled::Iter {
        self.tree.iter()
    }
}

#[cfg(test)]
#[path = "disk_tests.rs"]
mod tests;
