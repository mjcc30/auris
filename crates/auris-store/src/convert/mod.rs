//! The library of a data folder on SQLite, made from the one of sled at the first
//! start that finds no `library.sqlite` (#1166).
//!
//! Everything is made in `library-convert`, from a copy of the old folder, which
//! never changes. The last step renames a complete and checked file. Whatever
//! stops it before, the next start begins again.

use std::fs::File;
use std::path::Path;
use std::time::Instant;

use auris_core::contain;

use crate::files::{self, SQLITE, SQLITE_LOG, WORK_DIR, file_error, retry};
use crate::sled::{SledStore, available_bytes, room};
use crate::sqlite::{SETTINGS, Settings, SqliteStore, lock_folder};
use crate::{Digest, Result, Store, StoreError, open_sled};

mod fill;
mod old;

use old::Old;

/// Puts a picture of an Auris older than #935 where the library keeps them.
pub type KeepPicture<'a> = &'a mut dyn FnMut(&[u8]) -> Result<Digest>;

/// Disk space for the log of SQLite, and for what Auris writes meanwhile.
const MORE_BYTES: u64 = 64_000_000;

/// Opens the library of `data_dir` on SQLite, converted first if it is still on
/// sled. If that fails, it goes on with sled, and the next start tries again.
pub fn open_library(data_dir: &Path, keep: KeepPicture) -> Result<Box<dyn Store>> {
    open_with(data_dir, SETTINGS, &|| available_bytes(data_dir), keep)
}

fn open_with(
    dir: &Path,
    settings: Settings,
    free: &dyn Fn() -> Option<u64>,
    keep: KeepPicture,
) -> Result<Box<dyn Store>> {
    let lock = lock_folder(dir)?;
    let work = dir.join(WORK_DIR);
    let known = dir.join(SQLITE).exists();
    if known {
        // stopped after the rename
        if let Err(e) = retry(|| files::remove(&work)) {
            tracing::warn!("library: a copy made for the conversion is still there: {e}");
        }
    } else if old::exists(dir) {
        // sled can panic on a damaged file
        let converted = contain(|| convert(dir, settings, free, keep));
        let converted = converted.unwrap_or_else(|e| Err(StoreError::Damaged(e.to_string())));
        if let Err(e) = converted {
            let _ = retry(|| files::remove(&work));
            if matches!(e, StoreError::Busy(_)) {
                return Err(e);
            }
            tracing::error!(
                "library: NOT converted to SQLite, Auris goes on with the old library, which has \
                 not changed. Next try at the next start. Cause: {e}"
            );
            drop(lock);
            return open_sled(dir, None);
        }
    } else if std::fs::read_dir(dir.join("library")).is_ok_and(|mut files| files.next().is_some()) {
        tracing::warn!("library: the old folder has no file `db`, the library starts empty");
    }
    let store = SqliteStore::open_locked(dir, settings, lock)?;
    // only for a message: the start goes on without it
    let now = old::mark(dir).unwrap_or_default();
    if now.is_some() && now != store.converted_from()? {
        tracing::warn!(
            "library: the old folder is not as the conversion to SQLite left it. If an older Auris \
             was used since, what it changed, such as favorites or playlists, is not in this library"
        );
    }
    Ok(Box::new(store))
}

/// Makes `SQLITE` in `dir`, complete, or nothing.
fn convert(
    dir: &Path,
    settings: Settings,
    free: &dyn Fn() -> Option<u64>,
    keep: KeepPicture,
) -> Result<()> {
    let started = Instant::now();
    let work = dir.join(WORK_DIR);
    retry(|| files::remove(&work))?;
    // until the end: an older Auris must not change what is copied
    let old = Old::open(dir)?;
    let mark = old::mark(dir)?.unwrap_or_default();
    // the copy, the new library, and the pictures sled may still have
    room(free(), 3 * old.size() + MORE_BYTES)?;
    tracing::info!("library: conversion to SQLite, once. The old library stays as it is");
    at("start");
    let from = open_copy(&old, &work)?;
    at("copied");

    let new = work.join("new");
    let to = SqliteStore::open(&new, settings)?;
    let wanted = fill::fill(&from, &to, keep)?;
    drop(from);
    to.set_converted_from(&mark)?;
    to.close()?;
    at("filled");
    // read from the file, once closed
    let to = SqliteStore::open(&new, settings)?;
    wanted.check(&to)?;
    to.close()?;
    at("checked");

    let (made, file) = (new.join(SQLITE), dir.join(SQLITE));
    let synced = File::options().write(true).open(&made);
    let synced = synced.and_then(|file| file.sync_all());
    synced.map_err(|e| file_error(&made, &e))?;
    for name in SQLITE_LOG {
        // of a file that was deleted by hand: SQLite would add it to the new one
        files::remove(&dir.join(name))?;
    }
    retry(|| std::fs::rename(&made, &file)).map_err(|e| file_error(&file, &e))?;
    #[cfg(unix)]
    File::open(dir)
        .and_then(|dir| dir.sync_all())
        .map_err(|e| file_error(dir, &e))?;
    at("renamed");
    // the library is there: what is left is for the next start
    if let Err(e) = retry(|| files::remove(&work)) {
        tracing::warn!("library: the copy made for the conversion is still there: {e}");
    }
    let took = started.elapsed().as_secs_f64();
    tracing::info!("library: converted to SQLite in {took:.1} s: {wanted}");
    Ok(())
}

/// A copy of the old library, open.
fn open_copy(old: &Old, work: &Path) -> Result<SledStore> {
    let open = |name: &str, with_snapshots| {
        let copy = work.join(name);
        old.copy(&copy, with_snapshots)?;
        let opened = contain(|| SledStore::copy(&copy));
        opened.unwrap_or_else(|_| Err(StoreError::Damaged("sled stopped".into())))
    };
    match open("old", true) {
        // the snapshot tells sled where the records are. Without it, sled reads
        // them all again, up to the first damage
        Err(StoreError::Damaged(e)) => {
            let _ = files::remove(&work.join("old"));
            let store = open("again", false)?;
            tracing::error!(
                "library: the old library is damaged ({e}). It was read again from its start: what \
                 was stored last may be missing"
            );
            Ok(store)
        }
        opened => opened,
    }
}

/// Where a test stops Auris.
#[cfg(not(test))]
fn at(_step: &str) {}

#[cfg(test)]
mod fixture;
#[cfg(test)]
mod tests;
#[cfg(test)]
use tests::at;
