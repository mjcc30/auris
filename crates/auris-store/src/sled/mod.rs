//! The sled adapter, in the format of Auris 0.9: one tree per kind of record, JSON
//! values, and the lists of the user in one value each.
//!
//! sled gives neither a picture of the whole library nor a checksum of a value:
//! - `access` makes the picture: a change tells the open views what it replaces;
//! - a value damaged on the disk can be lost in silence, or stop the start: see
//!   the cases that `tests` names as not held.

use std::collections::{BTreeMap, HashMap};
use std::io::ErrorKind;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::thread::ThreadId;
use std::time::Duration;

use auris_core::MutexExt;
use sled::transaction::{TransactionError, Transactional};
use sled::{Batch, IVec};

use crate::{Change, OldPictures, Result, Store, StoreError, View, files};

mod access;
mod blobs;
mod disk;
mod index;
mod pictures;
mod salvage;
mod snapshot;
mod user;

use access::Access;
use blobs::Blobs;
use disk::{Disk, flush, within};
use pictures::Counting;

pub use disk::FreeBytes;
pub(crate) use disk::{available_bytes, room};

/// What the store writes in the data folder.
pub const DATA_DIRS: [&str; 3] = [pictures::INDEX_DIR, pictures::COPY_DIR, pictures::OLD_DIR];

const TRACKS: &str = "tracks";
const BY_URI: &str = "by_uri";
const ALBUMS: &str = "albums";
const ALBUM_BY_KEY: &str = "album_by_key";
const ARTISTS: &str = "artists";
const ARTIST_BY_KEY: &str = "artist_by_key";
/// Pictures stored by an Auris older than #935.
const OLD_COVERS: &str = "covers";
/// Track id -> sha256 of its picture. Not `covers`: an older Auris would serve
/// the digest as an image.
const COVER_REFS: &str = "cover_refs";
const BIOS: &str = "bios";
const LOUDNESS: &str = "lufs";
const UNREAD_DEPTHS: &str = "alac_depth_unread";
const RESTORED: &str = "restored";
const UNREAD_SOURCES: &str = "unread_sources";

const FAVORITES: &str = "favs";
const PINS: &str = "pins";
const HISTORY: &str = "history";
const SKIPS: &str = "skips";
const APP_QUEUE: &str = "app_queue";
const PLAYLISTS: &str = "playlists";
const SHARES: &str = "shares";
const RATINGS: &str = "ratings";
const BOOKMARKS: &str = "bookmarks";
const MATCH_CHOICES: &str = "match_overrides";

const USER: [&str; 10] = [
    FAVORITES,
    PINS,
    HISTORY,
    SKIPS,
    APP_QUEUE,
    PLAYLISTS,
    SHARES,
    RATINGS,
    BOOKMARKS,
    MATCH_CHOICES,
];
/// Without `COVER_REFS`, see `SledStore::on`.
const INDEX: [&str; 12] = [
    TRACKS,
    BY_URI,
    ALBUMS,
    ALBUM_BY_KEY,
    ARTISTS,
    ARTIST_BY_KEY,
    OLD_COVERS,
    BIOS,
    LOUDNESS,
    UNREAD_DEPTHS,
    RESTORED,
    UNREAD_SOURCES,
];

/// Time left to the disk to save a change. A scan can keep an SD card busy for
/// seconds: better a late answer than a change refused.
const SAVE_LIMIT: Duration = Duration::from_secs(20);
/// The same for a change larger than `LARGE_BYTES`.
const LARGE_LIMIT: Duration = Duration::from_secs(60);
const LARGE_BYTES: usize = 1_000_000;
/// To undo it: in memory only, unless sled no longer answers.
/// shortcut: an undo that ends later than this could replace a newer change,
/// wait for it without a limit if a disk ever does that.
const UNDO_LIMIT: Duration = Duration::from_secs(2);

/// Opens, or creates, the library of `data_dir`. `free` replaces the reading of
/// the free space of the disk.
pub fn open_sled(data_dir: &Path, free: Option<FreeBytes>) -> Result<Box<dyn Store>> {
    let db = pictures::open_index(data_dir, pictures::COPY_FREE_BYTES)?;
    Ok(Box::new(SledStore::on(db, data_dir, free)?))
}

/// By tree and by key: a value, or `None` for a record that is not there.
type Values = BTreeMap<&'static str, BTreeMap<Vec<u8>, Option<IVec>>>;
/// What a view or a change sees instead of the trees.
type Overlay = Arc<Mutex<Values>>;

pub(crate) struct SledStore {
    shared: Arc<Shared>,
    /// Held by a change from its first reading to the end of its sync.
    writer: Mutex<()>,
    /// Folder of the index before #935, if its pictures still have to move.
    old: PathBuf,
    data_dir: PathBuf,
    /// Reads go around what is damaged, see `salvage`.
    salvage: bool,
}

/// What a thread left behind by `within` needs too.
struct Shared {
    db: sled::Db,
    disk: Disk,
    blobs: Arc<Blobs>,
    has_cover_refs: AtomicBool,
    /// Threads that have a view, with what it must go on seeing, or a change.
    holders: Mutex<HashMap<ThreadId, Option<Overlay>>>,
    counting: Mutex<Counting>,
}

impl SledStore {
    fn on(db: sled::Db, data_dir: &Path, free: Option<FreeBytes>) -> Result<Self> {
        let dir = data_dir.join(pictures::INDEX_DIR);
        let free = free.unwrap_or_else(|| {
            let dir = dir.clone();
            Box::new(move || available_bytes(&dir))
        });
        let disk = Disk::new(&dir, free);
        disk.keep_reserve();
        for tree in INDEX.iter().chain(&USER) {
            db.open_tree(tree).map_err(error)?;
        }
        // An index that still has its pictures may be on a full disk, and a
        // single write makes sled move whole segments: opening writes nothing.
        let known = db.tree_names().iter().any(|t| *t == COVER_REFS);
        let old_covers = db.open_tree(OLD_COVERS).map_err(error)?;
        let has_cover_refs = known || old_covers.is_empty();
        if has_cover_refs {
            db.open_tree(COVER_REFS).map_err(error)?;
        }
        let shared = Shared {
            db,
            disk,
            blobs: Arc::new(Blobs::open(&dir)),
            has_cover_refs: AtomicBool::new(has_cover_refs),
            holders: Mutex::default(),
            counting: Mutex::default(),
        };
        Ok(SledStore {
            shared: Arc::new(shared),
            writer: Mutex::new(()),
            old: data_dir.join(pictures::OLD_DIR),
            data_dir: data_dir.to_path_buf(),
            salvage: false,
        })
    }

    /// A copy made to be converted: everything that can be read is given, what
    /// cannot is `Damaged`.
    pub(crate) fn copy(data_dir: &Path) -> Result<Self> {
        let db = pictures::open_index(data_dir, 0)?;
        let store = Self::on(db, data_dir, None)?;
        Ok(SledStore {
            salvage: true,
            ..store
        })
    }

    /// Writes `values` and returns once they are on the disk, or puts back what
    /// they replace. The caller holds `writer`.
    fn save(&self, mut values: Values, needs_more_room: bool) -> Result<()> {
        let shared = &self.shared;
        shared.disk.check(0)?;
        // the same value again costs no write
        let mut before = Values::new();
        for (name, records) in &mut values {
            let tree = shared.tree(name)?;
            let was = before.entry(*name).or_default();
            let mut failed = None;
            records.retain(|key, value| {
                let stored = tree.as_ref().map_or(Ok(None), |tree| tree.get(key));
                let stored = stored.unwrap_or_else(|e| {
                    failed = Some(e);
                    None
                });
                let new = stored != *value;
                if new {
                    was.insert(key.clone(), stored);
                }
                new
            });
            if let Some(e) = failed {
                return Err(error(e));
            }
        }
        values.retain(|_, records| !records.is_empty());
        before.retain(|_, records| !records.is_empty());
        if values.is_empty() {
            return Ok(());
        }
        let records = values.values().flatten();
        let size: usize = records
            .map(|(k, v)| k.len() + v.as_ref().map_or(0, |v| v.len()))
            .sum();
        if needs_more_room {
            // sled writes a page again each time a few of its records change
            shared.disk.check(disk::MIN_FREE_BYTES + 10 * size as u64)?;
        }
        shared.publish(&values, &before)?;
        let limit = if size > LARGE_BYTES {
            LARGE_LIMIT
        } else {
            SAVE_LIMIT
        };
        flush(&shared.db, &shared.blobs, limit).inspect_err(|e| {
            tracing::warn!("library: change not saved: {e}");
            // without `check`, and with a limit: sled may be what failed
            let shared = shared.clone();
            if let Err(e) = within(UNDO_LIMIT, move || shared.publish(&before, &values)) {
                tracing::warn!("library: change not undone: {e}");
            }
        })
    }
}

impl Shared {
    /// To read: `None` for a tree that is not made yet.
    fn tree(&self, name: &str) -> Result<Option<sled::Tree>> {
        if name == COVER_REFS && !self.has_cover_refs.load(Ordering::Acquire) {
            return Ok(None);
        }
        self.db.open_tree(name).map(Some).map_err(error)
    }

    /// Writes `values`, in memory, and keeps the open views on `before`, what
    /// these values replace. sled writes a transaction as one batch of its log,
    /// whatever its trees: a start after a crash finds it whole, or stops reading
    /// before it.
    fn publish(&self, values: &Values, before: &Values) -> Result<()> {
        // until the end: a view opens before all of it, or after
        let holders = self.holders.lock_or_recover();
        for view in holders.values().flatten() {
            let mut view = view.lock_or_recover();
            for (tree, records) in before {
                let seen = view.entry(tree).or_default();
                for (key, was) in records {
                    // one that is there already is older: it is what the view saw
                    seen.entry(key.clone()).or_insert_with(|| was.clone());
                }
            }
        }
        let (mut trees, mut batches) = (Vec::new(), Vec::new());
        for (name, records) in values {
            let mut batch = Batch::default();
            for (key, value) in records {
                match value {
                    Some(value) => batch.insert(&key[..], value),
                    None => batch.remove(&key[..]),
                }
            }
            trees.push(self.db.open_tree(name).map_err(error)?);
            batches.push(batch);
            if *name == COVER_REFS {
                self.has_cover_refs.store(true, Ordering::Release);
            }
        }
        let done = trees.transaction(|trees| {
            for (tree, batch) in trees.iter().zip(&batches) {
                tree.apply_batch(batch)?;
            }
            Ok(())
        });
        done.map_err(|e: TransactionError<()>| match e {
            TransactionError::Storage(e) => error(e),
            TransactionError::Abort(()) => StoreError::Io("transaction aborted".into()),
        })
    }
}

impl Store for SledStore {
    fn view(&self) -> Result<Box<dyn View + '_>> {
        Ok(Box::new(Access::view(self)?))
    }

    fn long_view(&self) -> Result<Box<dyn View + '_>> {
        self.view()
    }

    fn change(&self) -> Result<Box<dyn Change + '_>> {
        Ok(Box::new(Access::change(self)?))
    }

    fn check_room(&self, bytes: u64) -> Result<()> {
        self.shared.disk.check(bytes)
    }

    fn old_pictures(&self) -> Option<&dyn OldPictures> {
        Some(self)
    }

    /// sled goes on in memory until the end of Auris, and the next start finds
    /// nothing.
    fn reset(&self) -> Result<()> {
        files::remove_all(&self.data_dir)
    }
}

fn error(e: sled::Error) -> StoreError {
    match e {
        sled::Error::Io(e) => io_error(&e),
        e @ sled::Error::Corruption { .. } => StoreError::Damaged(e.to_string()),
        e => StoreError::Io(e.to_string()),
    }
}

fn io_error(e: &std::io::Error) -> StoreError {
    let text = e.to_string();
    match e.kind() {
        ErrorKind::StorageFull => StoreError::DiskFull(text),
        ErrorKind::PermissionDenied | ErrorKind::ReadOnlyFilesystem => StoreError::ReadOnly(text),
        // sled gives this error no kind of its own
        _ if text.contains("could not acquire lock") => StoreError::Busy(text),
        _ => StoreError::Io(text),
    }
}

#[cfg(test)]
mod tests;
