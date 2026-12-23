//! Moves the pictures of an index written before #935 out of sled.
//!
//! sled 0.34 neither shrinks its file nor frees the memory of a large value, so
//! the index is copied without them instead, in two steps that a kill can stop
//! anywhere:
//! 1. when the library opens: everything but the pictures goes to
//!    `library-new`, then `library` becomes `library-old` and `library-new`
//!    becomes `library`. No track depends on what follows.
//! 2. in the background: the pictures go from `library-old` to files, in
//!    batches. `library-old` is reopened for each one, which is the only way to
//!    get its memory back, and deleted after the last one.

use std::io::ErrorKind;
use std::ops::Bound;
use std::path::Path;
use std::sync::{Arc, Weak};
use std::time::Duration;

use auris_core::{AurisError, MutexExt, Result};

use crate::covers::{CoverStore, FLUSH_LIMIT, flush};
use crate::{TREE_COVERS, TREE_TRACKS, se};

pub(crate) const INDEX_DIR: &str = "library";
pub(crate) const COPY_DIR: &str = "library-new";
pub(crate) const OLD_DIR: &str = "library-old";

/// Progress of step 2, in the new index.
const TREE_MIGRATION: &str = "cover_migration";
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
/// Enough for the index; pictures are not in it any more.
const CACHE_BYTES: u64 = 64_000_000;
/// Free disk space without which the migration does not start: sled cannot open
/// an index on a full disk, so filling it would stop the server at every start.
/// A library of 16,000 tracks needs about 370 MB.
pub(crate) const COPY_FREE_BYTES: u64 = 512_000_000;

fn open_db(path: &Path) -> sled::Result<sled::Db> {
    sled::Config::new()
        .path(path)
        .cache_capacity(CACHE_BYTES)
        .open()
}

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

/// An error if the disk has less than `needed` free bytes, `None` if unknown.
pub(crate) fn room(free: Option<u64>, needed: u64) -> Result<()> {
    match free {
        Some(free) if free < needed => Err(AurisError::other(format!(
            "{} MB free on the disk, {} MB needed: free some space",
            free / 1_000_000,
            needed / 1_000_000
        ))),
        _ => Ok(()),
    }
}

/// Opens the index of `data_dir`, without its pictures if it had some and the
/// disk has `needed` free bytes.
pub(crate) fn open_index(data_dir: &Path, needed: u64) -> Result<sled::Db> {
    let [index, copy, old] = [INDEX_DIR, COPY_DIR, OLD_DIR].map(|d| data_dir.join(d));
    if !index.exists() && old.exists() {
        // stopped between the two renames, so the copy is complete
        std::fs::rename(if copy.exists() { &copy } else { &old }, &index)?;
    }
    let db = open_db(&index).map_err(se)?;
    // `library-old` first: an index filled again by an older Auris waits for the
    // next start, `CoverStore` reads its pictures where they are
    if old.exists() || db.open_tree(TREE_COVERS).map_err(se)?.is_empty() {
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
        return Err(AurisError::other(
            "library: the index could not be put back, start Auris again",
        ));
    }
    retry(|| open_db(&index)).map_err(se)
}

/// Copies every tree but the pictures, those of a newer Auris included.
fn copy_index(from: &sled::Db, copy: &Path) -> Result<()> {
    if copy.exists() {
        std::fs::remove_dir_all(copy)?;
    }
    let to = open_db(copy).map_err(se)?;
    for name in from.tree_names() {
        if name == TREE_COVERS || name == TREE_MIGRATION {
            continue;
        }
        let dest = to.open_tree(&name).map_err(se)?;
        for entry in &from.open_tree(&name).map_err(se)? {
            let (key, value) = entry.map_err(se)?;
            dest.insert(key, value).map_err(se)?;
        }
    }
    flush(&to, copy, FLUSH_LIMIT)?;
    // sled never syncs these: the values too large for its main file
    for blob in std::fs::read_dir(copy.join("blobs"))? {
        let file = std::fs::OpenOptions::new().write(true).open(blob?.path())?;
        file.sync_all()?;
    }
    Ok(())
}

/// Step 2 in the background, if there is a `library-old`. Stops when the
/// library is dropped.
pub(crate) fn spawn(data_dir: &Path, covers: &Arc<CoverStore>) {
    let old = data_dir.join(OLD_DIR);
    if !old.exists() {
        return;
    }
    let covers = Arc::downgrade(covers);
    std::thread::spawn(move || {
        if let Err(e) = move_covers(&old, &covers) {
            tracing::warn!(
                "library: moving the covers stopped: {e}. Next try at the next start. If \
                 it stops again with enough free space, scan the library to get them back \
                 and delete {}",
                old.display()
            );
        }
    });
}

fn move_covers(old: &Path, covers: &Weak<CoverStore>) -> Result<()> {
    while let Some(covers) = covers.upgrade() {
        if move_batch(old, &covers, BATCH_BYTES)? {
            continue;
        }
        covers.settle()?;
        retry(|| std::fs::remove_dir_all(old))?;
        tracing::info!("library: covers moved out of the index");
        break;
    }
    Ok(())
}

/// Moves about `max_bytes` of pictures; `false` when none is left.
fn move_batch(old: &Path, covers: &CoverStore, max_bytes: usize) -> Result<bool> {
    let open = || covers.db.open_tree(TREE_MIGRATION).map_err(se);
    let started = covers.db.tree_names().iter().any(|t| *t == TREE_MIGRATION);
    if started && open()?.contains_key(DONE).map_err(se)? {
        return Ok(false);
    }
    // the pictures of a batch, and as much left for the index and the rest;
    // before any write, creating the tree included: on a full disk, one is
    // enough for sled to destroy the index
    let needed = (max_bytes as u64).saturating_mul(2);
    room(fs2::available_space(old).ok(), needed)?;
    let progress = open()?;
    start_try(covers, &progress)?;
    let moved = copy_batch(old, covers, &progress, max_bytes);
    end_try(covers, &progress)?;
    moved
}

/// Whether the batch in progress is in `TRIES`.
#[derive(Default, PartialEq)]
pub(crate) enum Counting {
    #[default]
    Idle,
    Counted,
    /// The server stops: no batch counts any more.
    Stopped,
}

/// Counts a batch before it starts: a death leaves the count.
fn start_try(covers: &CoverStore, progress: &sled::Tree) -> Result<()> {
    let tries = progress.get(TRIES).map_err(se)?.map_or(0, |v| v[0]);
    if tries >= MAX_TRIES {
        return Err(AurisError::other(format!(
            "Auris died {tries} times while reading it"
        )));
    }
    {
        let mut counting = covers.counting.lock_or_recover();
        if *counting == Counting::Stopped {
            return Ok(());
        }
        progress.insert(TRIES, &[tries + 1]).map_err(se)?;
        *counting = Counting::Counted;
    }
    progress.flush().map_err(se)?;
    Ok(())
}

/// `TRIES` is still set only if the process died on the way.
fn end_try(covers: &CoverStore, progress: &sled::Tree) -> Result<()> {
    {
        let mut counting = covers.counting.lock_or_recover();
        progress.remove(TRIES).map_err(se)?;
        if *counting == Counting::Counted {
            *counting = Counting::Idle;
        }
    }
    progress.flush().map_err(se)?;
    Ok(())
}

/// A normal stop is not a death: takes the batch in progress out of the count,
/// and only that one. The caller flushes.
pub(crate) fn stop_counting(covers: &CoverStore) -> Result<()> {
    let mut counting = covers.counting.lock_or_recover();
    if std::mem::replace(&mut *counting, Counting::Stopped) == Counting::Counted {
        let progress = covers.db.open_tree(TREE_MIGRATION).map_err(se)?;
        let tries = progress.get(TRIES).map_err(se)?.map_or(0, |v| v[0]);
        progress
            .insert(TRIES, &[tries.saturating_sub(1)])
            .map_err(se)?;
    }
    Ok(())
}

fn copy_batch(
    old: &Path,
    covers: &CoverStore,
    progress: &sled::Tree,
    max_bytes: usize,
) -> Result<bool> {
    let from = retry(|| open_db(old)).map_err(se)?;
    let pictures = from.open_tree(TREE_COVERS).map_err(se)?;
    let tracks = covers.db.open_tree(TREE_TRACKS).map_err(se)?;
    let after = progress
        .get(CURSOR)
        .map_err(se)?
        .map_or(Bound::Unbounded, Bound::Excluded);
    let mut read = 0;
    // by track and not by picture: sled cannot step over a page it cannot read
    for id in tracks.range((after, Bound::Unbounded)).keys() {
        let id = id.map_err(se)?;
        match pictures.get(&id) {
            Ok(Some(bytes)) => {
                covers.import(&id, &bytes)?;
                read += bytes.len();
            }
            Ok(None) => {}
            Err(e) if is_damage(&e) => tracing::warn!("library: unreadable cover skipped: {e}"),
            Err(e) => return Err(se(e)),
        }
        if read >= max_bytes {
            progress.insert(CURSOR, id).map_err(se)?;
            return Ok(true);
        }
    }
    progress.insert(DONE, &[]).map_err(se)?;
    Ok(false)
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
#[path = "migrate_tests.rs"]
mod tests;
