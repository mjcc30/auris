//! The folders of sled, read without changing them: sled writes as soon as it
//! opens one, so a copy is what it opens.

use std::fs::File;
use std::io::{Read, Seek};
use std::path::{Path, PathBuf};
use std::time::UNIX_EPOCH;

use crate::files::{Lock, file_error, lock};
use crate::{DATA_DIRS, Result};

/// The file of sled that has the records, and its lock.
const DB: &str = "db";

pub(super) struct Old {
    dir: PathBuf,
    /// From the data folder, with their size.
    files: Vec<(PathBuf, u64)>,
    /// Keep every other Auris away, an older one too. By path of their `DB`.
    locks: Vec<(PathBuf, Lock)>,
}

/// Whether `dir` has a library of sled.
pub(super) fn exists(dir: &Path) -> bool {
    DATA_DIRS.iter().any(|d| dir.join(d).join(DB).is_file())
}

impl Old {
    /// `Busy` if an Auris has it.
    pub(super) fn open(dir: &Path) -> Result<Self> {
        let [index, copy, old] = DATA_DIRS;
        // next to an index, the copy is not finished (#935)
        let all = match dir.join(index).exists() {
            true => vec![index, old],
            false => vec![copy, old],
        };
        let (mut files, mut locks) = (Vec::new(), Vec::new());
        for name in all {
            let db = Path::new(name).join(DB);
            if dir.join(&db).is_file() {
                locks.push((db.clone(), lock(&dir.join(db))?));
                let found = list(dir, Path::new(name))?;
                files.extend(found.into_iter().map(|(path, size, _)| (path, size)));
            }
        }
        Ok(Old {
            dir: dir.to_path_buf(),
            files,
            locks,
        })
    }

    /// To keep the other Auris away for longer.
    pub(super) fn into_locks(self) -> Vec<Lock> {
        self.locks.into_iter().map(|(_, lock)| lock).collect()
    }

    pub(super) fn size(&self) -> u64 {
        self.files.iter().map(|(_, size)| size).sum()
    }

    /// Into the data folder `to`.
    pub(super) fn copy(&self, to: &Path, with_snapshots: bool) -> Result<()> {
        for (path, _) in &self.files {
            let name = path.file_name().unwrap_or_default().to_string_lossy();
            let left = name == "reserve" || name.starts_with("damaged-");
            if left || (name.starts_with("snap.") && !with_snapshots) {
                continue;
            }
            let (from, to) = (self.dir.join(path), to.join(path));
            let folder = to.parent().unwrap_or(&to);
            std::fs::create_dir_all(folder).map_err(|e| file_error(folder, &e))?;
            let locked = self.locks.iter().find(|(db, _)| db == path);
            let copied = match locked {
                // on Windows, only who has the lock can read the file
                Some((_, lock)) => copy_open(&lock.file, &to),
                None => File::open(&from).and_then(|from| copy_open(&from, &to)),
            };
            copied.map_err(|e| file_error(&from, &e))?;
        }
        Ok(())
    }
}

fn copy_open(mut from: &File, to: &Path) -> std::io::Result<()> {
    from.rewind()?;
    std::io::copy(&mut from.by_ref(), &mut File::create(to)?).map(drop)
}

/// Changes when an Auris opens the old library, or when a copy of the data folder
/// does not keep the dates. `None` if it is no longer there.
pub(super) fn mark(dir: &Path) -> Result<Option<String>> {
    if !exists(dir) {
        return Ok(None);
    }
    let mut all = Vec::new();
    for name in DATA_DIRS.iter().filter(|name| dir.join(name).is_dir()) {
        all.extend(list(dir, Path::new(name))?);
    }
    all.sort();
    let sum = crc32fast::hash(format!("{all:?}").as_bytes());
    Ok(Some(format!("{sum:08x}")))
}

/// Every file under `folder`: its path from `dir`, its size, its date.
fn list(dir: &Path, folder: &Path) -> Result<Vec<(PathBuf, u64, u128)>> {
    let mut all = Vec::new();
    let error = |e: std::io::Error| file_error(&dir.join(folder), &e);
    for entry in std::fs::read_dir(dir.join(folder)).map_err(error)? {
        let entry = entry.map_err(error)?;
        let path = folder.join(entry.file_name());
        if entry.path().is_dir() {
            all.extend(list(dir, &path)?);
            continue;
        }
        let about = std::fs::metadata(entry.path()).map_err(error)?;
        let changed = about.modified().ok();
        let changed = changed.and_then(|at| at.duration_since(UNIX_EPOCH).ok());
        let changed = changed.map_or(0, |since| since.as_nanos());
        all.push((path, about.len(), changed));
    }
    Ok(all)
}
