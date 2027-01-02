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

use crate::files::{self, Lock, SQLITE, SQLITE_LOG, WORK_DIR, file_error, retry};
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
    let (lock, free) = (lock_folder(data_dir)?, || available_bytes(data_dir));
    open_with(data_dir, lock, SETTINGS, &free, keep)
}

fn open_with(
    dir: &Path,
    lock: Lock,
    settings: Settings,
    free: &dyn Fn() -> Option<u64>,
    keep: KeepPicture,
) -> Result<Box<dyn Store>> {
    let work = dir.join(WORK_DIR);
    // until Auris stops: one without the switch, or an older one, must not change
    // what is copied, nor remove pictures that only this library names
    let old = match Old::open(dir) {
        Err(e @ StoreError::Busy(_)) => return Err(e),
        old => old,
    };
    if dir.join(SQLITE).exists() {
        // stopped after the rename
        if let Err(e) = retry(|| files::remove(&work)) {
            tracing::warn!("library: a copy made for the conversion is still there: {e}");
        }
    } else {
        // sled can panic on a damaged file
        let made = contain(|| make(dir, lock.held, &old, settings, free, keep));
        let made = made.unwrap_or_else(|e| Err(StoreError::Damaged(e.to_string())));
        if let Err(e) = made {
            let _ = retry(|| files::remove(&work));
            tracing::error!(
                "library: NOT converted to SQLite, Auris goes on with sled, where nothing has \
                 changed. Next try at the next start. Cause: {e}"
            );
            drop((lock, old));
            return open_sled(dir, None);
        }
    }
    let mut store = SqliteStore::open_locked(dir, settings, lock)?;
    match old {
        Ok(old) => store.keep_locked(old.into_locks()),
        Err(e) => tracing::warn!("library: the old folder is not locked: {e}"),
    }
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
fn make(
    dir: &Path,
    locked: bool,
    old: &Result<Old>,
    settings: Settings,
    free: &dyn Fn() -> Option<u64>,
    keep: KeepPicture,
) -> Result<()> {
    if !locked {
        let why = "its disk has no file locks, and SQLite needs them";
        return Err(StoreError::Io(format!("{}: {why}", dir.display())));
    }
    let old = old.as_ref().map_err(Clone::clone)?;
    let work = dir.join(WORK_DIR);
    retry(|| files::remove(&work))?;
    if old::exists(dir) {
        return convert(dir, old, settings, free, keep);
    }
    if std::fs::read_dir(dir.join("library")).is_ok_and(|mut files| files.next().is_some()) {
        tracing::warn!("library: the old folder has no file `db`, the library starts empty");
    }
    let new = work.join("new");
    SqliteStore::open(&new, settings)?.close()?;
    place(&new, dir)
}

fn convert(
    dir: &Path,
    old: &Old,
    settings: Settings,
    free: &dyn Fn() -> Option<u64>,
    keep: KeepPicture,
) -> Result<()> {
    let started = Instant::now();
    let work = dir.join(WORK_DIR);
    let mark = old::mark(dir)?.unwrap_or_default();
    // the copy, the new library, and the pictures sled may still have
    room(free(), 3 * old.size() + MORE_BYTES)?;
    tracing::info!("library: conversion to SQLite, once. The old library stays as it is");
    at("start");
    let from = open_copy(old, &work)?;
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
    place(&new, dir)?;
    let took = started.elapsed().as_secs_f64();
    tracing::info!("library: converted to SQLite in {took:.1} s: {wanted}");
    Ok(())
}

/// Gives the library of the folder `new`, complete and closed, its name in `dir`.
fn place(new: &Path, dir: &Path) -> Result<()> {
    let (made, file) = (new.join(SQLITE), dir.join(SQLITE));
    let synced = File::options().write(true).open(&made);
    let synced = synced.and_then(|file| file.sync_all());
    synced.map_err(|e| file_error(&made, &e))?;
    for name in SQLITE_LOG {
        // of a file that was deleted by hand: SQLite would add it to the new one
        files::remove(&dir.join(name))?;
    }
    retry(|| std::fs::rename(&made, &file)).map_err(|e| file_error(&file, &e))?;
    // From here on the next start opens this file. An error would send Auris to
    // sled, and what is done there would be lost.
    #[cfg(unix)]
    if let Err(e) = File::open(dir).and_then(|dir| dir.sync_all()) {
        tracing::warn!("library: {} not synced: {e}", dir.display());
    }
    at("renamed");
    if let Err(e) = retry(|| files::remove(&dir.join(WORK_DIR))) {
        tracing::warn!("library: the copy made for the conversion is still there: {e}");
    }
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
mod fill_tests;
#[cfg(test)]
mod fixture;
#[cfg(test)]
mod start_tests;
#[cfg(test)]
mod tests;
#[cfg(test)]
use tests::at;
