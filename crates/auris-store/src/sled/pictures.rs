//! Moves the pictures of an index written before #935 out of sled.
//!
//! sled 0.34 neither shrinks its file nor frees the memory of a large value, so
//! the index is copied without them instead, in two steps that a kill can stop
//! anywhere:
//! 1. when the library opens: everything but the pictures goes to
//!    `library-new`, then `library` becomes `library-old` and `library-new`
//!    becomes `library`. No track depends on what follows.
//! 2. in the background: the library puts the pictures of `library-old` in files,
//!    in batches. `library-old` is reopened for each one, which is the only way to
//!    get its memory back, and deleted after the last one.

use std::io::ErrorKind;
use std::ops::Bound;
use std::path::Path;
use std::sync::Arc;
use std::time::Duration;

use auris_core::MutexExt;
use sled::Tree;

use super::blobs::Blobs;
use super::disk::{flush, open_db, room, within};
use super::{LARGE_LIMIT, OLD_COVERS, Shared, SledStore, TRACKS, error, io_error};
use crate::{KeepPictures, OldPictures, Result, StoreError};

pub(super) const INDEX_DIR: &str = "library";
pub(super) const COPY_DIR: &str = "library-new";
pub(super) const OLD_DIR: &str = "library-old";

/// Progress of step 2, in the new index.
const MIGRATION: &str = "cover_migration";
/// Last track id whose picture was moved.
const CURSOR: &str = "cursor";
/// Batches started since the last one that ended.
const TRIES: &str = "tries";
const DONE: &str = "done";

/// A release build aborts on a panic: a damaged `library-old` that makes sled
/// panic must not stop the server at every start.
const MAX_TRIES: u8 = 5;
/// Picture bytes read per batch: what sled holds in memory at once.
const BATCH_BYTES: usize = 64_000_000;
/// Picture bytes given at once: each time costs a sync of the index.
const GIVEN_BYTES: usize = 8_000_000;
/// Free disk space without which the migration does not start: sled cannot open
/// an index on a full disk, so filling it would stop the server at every start.
/// A library of 16,000 tracks needs about 370 MB.
pub(super) const COPY_FREE_BYTES: u64 = 512_000_000;
/// Time left to the disk when Auris stops: Docker kills a container that takes
/// 10 s to stop.
const STOP_LIMIT: Duration = Duration::from_secs(5);

/// sled releases its files a moment after the last handle is dropped.
fn retry<T, E>(mut f: impl FnMut() -> std::result::Result<T, E>) -> std::result::Result<T, E> {
    for _ in 0..100 {
        if let Ok(v) = f() {
            return Ok(v);
        }
        std::thread::sleep(Duration::from_millis(50));
    }
    f()
}

/// Opens the index of `data_dir`, without its pictures if it had some and the
/// disk has `needed` free bytes.
pub(super) fn open_index(data_dir: &Path, needed: u64) -> Result<sled::Db> {
    let [index, copy, old] = [INDEX_DIR, COPY_DIR, OLD_DIR].map(|d| data_dir.join(d));
    if !index.exists() && old.exists() {
        // stopped between the two renames, so the copy is complete
        let whole = if copy.exists() { &copy } else { &old };
        std::fs::rename(whole, &index).map_err(|e| io_error(&e))?;
    }
    let db = open_db(&index)?;
    // `library-old` first: an index filled again by an older Auris waits for the
    // next start, `picture` reads them where they are
    if old.exists() || db.open_tree(OLD_COVERS).map_err(error)?.is_empty() {
        return Ok(db);
    }
    tracing::info!("library: moving the covers out of the index (once, #935)");
    let copied =
        room(fs2::available_space(data_dir).ok(), needed).and_then(|()| copy_index(&db, &copy));
    if let Err(e) = copied {
        tracing::warn!("library: covers stay in the index until the next start: {e}");
        let _ = std::fs::remove_dir_all(&copy);
        return Ok(db);
    }
    drop(db);
    let swapped = retry(|| std::fs::rename(&index, &old)).and_then(|()| {
        std::fs::rename(&copy, &index).inspect_err(|_| {
            let _ = retry(|| std::fs::rename(&old, &index));
        })
    });
    if let Err(e) = swapped {
        tracing::warn!("library: covers stay in the index until the next start: {e}");
    }
    if !index.exists() {
        // sled would create an empty one, and `library-old` would be deleted
        return Err(StoreError::Io(
            "library: the index could not be put back, start Auris again".into(),
        ));
    }
    retry(|| open_db(&index))
}

/// Copies every tree but the pictures, those of a newer Auris included.
fn copy_index(from: &sled::Db, copy: &Path) -> Result<()> {
    if copy.exists() {
        std::fs::remove_dir_all(copy).map_err(|e| io_error(&e))?;
    }
    let to = open_db(copy)?;
    let blobs = Arc::new(Blobs::open(copy));
    for name in from.tree_names() {
        if name == OLD_COVERS || name == MIGRATION {
            continue;
        }
        let dest = to.open_tree(&name).map_err(error)?;
        for entry in &from.open_tree(&name).map_err(error)? {
            let (key, value) = entry.map_err(error)?;
            dest.insert(key, value).map_err(error)?;
        }
    }
    flush(&to, &blobs, LARGE_LIMIT)
}

/// Whether the batch in progress is in `TRIES`.
#[derive(Default, PartialEq)]
pub(super) enum Counting {
    #[default]
    Idle,
    Counted,
    /// Auris stops: no batch counts any more.
    Stopped,
}

impl OldPictures for SledStore {
    fn picture(&self, track_id: &str) -> Result<Option<Vec<u8>>> {
        let pictures = self.shared.db.open_tree(OLD_COVERS).map_err(error)?;
        let found = pictures.get(track_id).map_err(error)?;
        Ok(found.map(|picture| picture.to_vec()))
    }

    fn waiting(&self) -> bool {
        self.old.exists()
    }

    fn move_some(&self, keep: KeepPictures) -> Result<bool> {
        if !self.waiting() {
            return Ok(false);
        }
        let moved = self.move_batch(BATCH_BYTES, keep).and_then(|more| {
            if !more {
                retry(|| std::fs::remove_dir_all(&self.old)).map_err(|e| io_error(&e))?;
                tracing::info!("library: covers moved out of the index");
            }
            Ok(more)
        });
        moved.inspect_err(|e| {
            tracing::warn!(
                "library: moving the covers stopped: {e}. Next try at the next start. If it stops \
                 again with enough free space, scan the library to get them back and delete {}",
                self.old.display()
            );
        })
    }

    /// Takes the batch in progress out of the count, and only that one.
    fn stop(&self) -> Result<()> {
        let shared = self.shared.clone();
        // all of it: sled may be stuck
        within(STOP_LIMIT, move || {
            let mut counting = shared.counting.lock_or_recover();
            if std::mem::replace(&mut *counting, Counting::Stopped) != Counting::Counted {
                return Ok(());
            }
            let progress = shared.progress()?;
            shared.disk.check(0)?;
            let tries = tries(&progress)?.saturating_sub(1);
            progress.insert(TRIES, &[tries]).map_err(error)?;
            flush(&progress, &shared.blobs, STOP_LIMIT)
        })
    }
}

impl Shared {
    fn progress(&self) -> Result<Tree> {
        self.db.open_tree(MIGRATION).map_err(error)
    }
}

fn tries(progress: &Tree) -> Result<u8> {
    let tries = progress.get(TRIES).map_err(error)?;
    Ok(tries.and_then(|v| v.first().copied()).unwrap_or(0))
}

impl SledStore {
    /// Moves about `max_bytes` of pictures; `false` when none is left.
    fn move_batch(&self, max_bytes: usize, keep: KeepPictures) -> Result<bool> {
        let shared = &self.shared;
        let started = shared.db.tree_names().iter().any(|t| *t == MIGRATION);
        if started && shared.progress()?.contains_key(DONE).map_err(error)? {
            return Ok(false);
        }
        // the pictures of a batch, and as much left for the index and the rest;
        // before any write, creating the tree included: on a full disk, one is
        // enough for sled to destroy the index
        let needed = (max_bytes as u64).saturating_mul(2);
        room(fs2::available_space(&self.old).ok(), needed)?;
        let progress = shared.progress()?;
        self.start_try(&progress)?;
        let moved = self.give_batch(&progress, max_bytes, keep);
        self.end_try(&progress)?;
        moved
    }

    /// Counts a batch before it starts: a death leaves the count.
    fn start_try(&self, progress: &Tree) -> Result<()> {
        let tries = tries(progress)?;
        if tries >= MAX_TRIES {
            return Err(StoreError::Io(format!(
                "Auris died {tries} times while reading {}",
                self.old.display()
            )));
        }
        {
            let mut counting = self.shared.counting.lock_or_recover();
            if *counting == Counting::Stopped {
                return Ok(());
            }
            self.shared.disk.check(0)?;
            progress.insert(TRIES, &[tries + 1]).map_err(error)?;
            *counting = Counting::Counted;
        }
        progress.flush().map(drop).map_err(error)
    }

    /// `TRIES` is still set only if the process died on the way.
    fn end_try(&self, progress: &Tree) -> Result<()> {
        {
            let mut counting = self.shared.counting.lock_or_recover();
            self.shared.disk.check(0)?;
            progress.remove(TRIES).map_err(error)?;
            if *counting == Counting::Counted {
                *counting = Counting::Idle;
            }
        }
        progress.flush().map(drop).map_err(error)
    }

    fn give_batch(&self, progress: &Tree, max_bytes: usize, keep: KeepPictures) -> Result<bool> {
        let from = retry(|| open_db(&self.old))?;
        let pictures = from.open_tree(OLD_COVERS).map_err(error)?;
        let tracks = self.shared.db.open_tree(TRACKS).map_err(error)?;
        let after = progress
            .get(CURSOR)
            .map_err(error)?
            .map_or(Bound::Unbounded, Bound::Excluded);
        let (mut read, mut waiting, mut some) = (0, 0, Vec::new());
        // by track and not by picture: sled cannot step over a page it cannot read
        for id in tracks.range((after, Bound::Unbounded)).keys() {
            let id = id.map_err(error)?;
            match pictures.get(&id) {
                Ok(Some(bytes)) => {
                    read += bytes.len();
                    waiting += bytes.len();
                    some.push((String::from_utf8_lossy(&id).into_owned(), bytes.to_vec()));
                }
                Ok(None) => {}
                Err(e) if is_damage(&e) => tracing::warn!("library: unreadable cover skipped: {e}"),
                Err(e) => return Err(error(e)),
            }
            if waiting >= GIVEN_BYTES || read >= max_bytes {
                keep(&some)?;
                some.clear();
                waiting = 0;
            }
            if read >= max_bytes {
                self.shared.disk.check(0)?;
                progress.insert(CURSOR, id).map_err(error)?;
                return Ok(true);
            }
        }
        if !some.is_empty() {
            keep(&some)?;
        }
        self.shared.disk.check(0)?;
        progress.insert(DONE, &[]).map_err(error)?;
        Ok(false)
    }
}

/// The picture itself is lost, as opposed to a disk that does not answer.
fn is_damage(e: &sled::Error) -> bool {
    match e {
        sled::Error::Corruption { .. } => true,
        sled::Error::Io(e) => matches!(e.kind(), ErrorKind::NotFound | ErrorKind::UnexpectedEof),
        _ => false,
    }
}

#[cfg(test)]
#[path = "pictures_tests.rs"]
mod tests;
