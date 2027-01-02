//! Cover images: one file per distinct picture in `library-covers/`, named by
//! its sha256. The store only holds the digest of the picture of each track
//! (#935), and the pictures an older Auris put in it until they are moved here.

use std::collections::HashSet;
use std::io::{self, Cursor, Read, Seek, SeekFrom};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::{Arc, Mutex, MutexGuard};

use auris_core::{AurisError, MutexExt, Result, contain, to_hex, write_atomic};
use auris_store::{Change, Digest, Store, StoreError};
use sha2::{Digest as _, Sha256};

use crate::store::{change, waiting};

pub(crate) const COVERS_DIR: &str = "library-covers";

/// A part of a picture, for who sends it piece by piece.
pub struct CoverPart {
    /// Of the whole picture, in bytes.
    pub size: u64,
    /// Its first bytes, which tell its format.
    pub head: Vec<u8>,
    pub bytes: Vec<u8>,
}

impl CoverPart {
    fn read(mut picture: impl Read + Seek, offset: u64, most: usize) -> io::Result<Self> {
        let size = picture.seek(SeekFrom::End(0))?;
        let mut bytes_at = |at: u64, most: usize| {
            let mut bytes = Vec::new();
            picture.seek(SeekFrom::Start(at.min(size)))?;
            picture.by_ref().take(most as u64).read_to_end(&mut bytes)?;
            io::Result::Ok(bytes)
        };
        Ok(CoverPart {
            size,
            head: bytes_at(0, 16)?,
            bytes: bytes_at(offset, most)?,
        })
    }
}

/// Where the picture of a track is.
enum Picture {
    File(PathBuf, Digest),
    /// Still in the store.
    Old(Vec<u8>),
}

/// What the threads in the background need of a library: dropped with it, they
/// stop.
pub(crate) struct CoverStore {
    pub(crate) store: Arc<dyn Store>,
    dir: PathBuf,
    /// Held from the file to its digest in the store, so that `sweep` sees both
    /// or none. Taken before a change.
    writing: Mutex<()>,
    /// Sources of the `config.toml` a restore has put back: the next start reads
    /// it. Taken before a change, see `relink`.
    pub(crate) next_sources: Mutex<HashSet<String>>,
    /// How many factory resets: a scan that began before one is over.
    resets: AtomicU32,
}

impl CoverStore {
    pub(crate) fn open(data_dir: &Path, store: Arc<dyn Store>) -> Result<Self> {
        let dir = data_dir.join(COVERS_DIR);
        std::fs::create_dir_all(&dir)?;
        Ok(CoverStore {
            store,
            dir,
            writing: Mutex::new(()),
            next_sources: Mutex::default(),
            resets: AtomicU32::new(0),
        })
    }

    /// `store::change`, for who has no `Library`.
    pub(crate) fn change<T, E: From<AurisError>>(
        &self,
        work: impl FnOnce(&mut dyn Change) -> std::result::Result<T, E>,
    ) -> std::result::Result<T, E> {
        change(&*self.store, work)
    }

    fn file(&self, digest: &Digest) -> PathBuf {
        self.dir.join(to_hex(digest))
    }

    fn find(&self, track_id: &str) -> Option<Picture> {
        let digest = self.store.view().and_then(|v| v.cover(track_id)).ok()?;
        if let Some(digest) = digest {
            return Some(Picture::File(self.file(&digest), digest));
        }
        let old = self.store.old_pictures()?;
        old.picture(track_id).ok()?.map(Picture::Old)
    }

    pub(crate) fn get(&self, track_id: &str) -> Option<Vec<u8>> {
        let (path, digest) = match self.find(track_id)? {
            Picture::File(path, digest) => (path, digest),
            Picture::Old(bytes) => return Some(bytes),
        };
        let bytes = std::fs::read(&path).ok()?;
        if Sha256::digest(&bytes)[..] != digest {
            remove_damaged(&path);
            return None;
        }
        Some(bytes)
    }

    /// `most` bytes of the picture from `offset`, without the rest in memory. The
    /// first part checks the whole file, as `get` does.
    pub(crate) fn part(&self, track_id: &str, offset: u64, most: usize) -> Option<CoverPart> {
        let (path, digest) = match self.find(track_id)? {
            Picture::File(path, digest) => (path, digest),
            Picture::Old(bytes) => return CoverPart::read(Cursor::new(bytes), offset, most).ok(),
        };
        let mut file = std::fs::File::open(&path).ok()?;
        if offset == 0 {
            let mut found = Sha256::new();
            io::copy(&mut file, &mut found).ok()?;
            if found.finalize()[..] != digest {
                remove_damaged(&path);
                return None;
            }
        }
        CoverPart::read(file, offset, most).ok()
    }

    /// Whether `get` has a picture to read, without checking it.
    pub(crate) fn has(&self, track_id: &str) -> bool {
        match self.find(track_id) {
            Some(Picture::File(path, _)) => path.is_file(),
            found => found.is_some(),
        }
    }

    /// To hold from `write` to the change that names the picture.
    pub(crate) fn writing(&self) -> MutexGuard<'_, ()> {
        waiting(|| self.writing.lock_or_recover())
    }

    /// Writes the file of a picture. The caller holds `writing`.
    pub(crate) fn write(&self, digest: &Digest, picture: &[u8]) -> Result<()> {
        Ok(write(&self.dir, digest, picture)?)
    }

    pub(crate) fn resets(&self) -> u32 {
        self.resets.load(Ordering::Acquire)
    }

    /// See `Library::reset`.
    pub(crate) fn reset(&self) -> Result<()> {
        let _writing = self.writing();
        self.resets.fetch_add(1, Ordering::AcqRel);
        waiting(|| self.store.reset())?;
        match std::fs::remove_dir_all(&self.dir) {
            Err(e) if e.kind() != io::ErrorKind::NotFound => Err(e.into()),
            _ => Ok(()),
        }
    }

    /// Stores (or replaces) the picture of a track.
    pub(crate) fn put(&self, track_id: &str, picture: &[u8]) -> Result<()> {
        // before the file: it takes room too
        self.store.check_room(0)?;
        let digest = digest_of(picture);
        let _writing = self.writing();
        self.write(&digest, picture)?;
        self.change(|c| Ok(c.set_cover(track_id, Some(&digest))?))
    }

    /// Writes pictures of an older Auris: one stored since then wins.
    fn import(&self, pictures: &[(String, Vec<u8>)]) -> auris_store::Result<()> {
        let _writing = self.writing();
        let mut new = Vec::new();
        for (track_id, picture) in pictures {
            if self.store.view()?.cover(track_id)?.is_none() {
                let digest = digest_of(picture);
                let written = self.write(&digest, picture);
                written.map_err(|e| StoreError::Io(e.to_string()))?;
                new.push((track_id, digest));
            }
        }
        let mut change = self.store.change()?;
        for (track_id, digest) in new {
            change.set_cover(track_id, Some(&digest))?;
        }
        change.commit()
    }

    /// Removes the pictures without a track. After the change that drops them: a
    /// kill leaves a file too many, never one less.
    pub(crate) fn sweep(&self) -> Result<()> {
        let _writing = self.writing();
        let used: HashSet<String> = {
            let view = self.store.long_view()?;
            let used = view.covers()?.iter().map(|d| to_hex(d)).collect();
            if view.damaged() > 0 {
                tracing::warn!("library: no picture removed, the names of some are damaged");
                return Ok(());
            }
            used
        };
        for entry in std::fs::read_dir(&self.dir)? {
            let entry = entry?;
            let unused = !entry
                .file_name()
                .to_str()
                .is_some_and(|name| used.contains(name));
            if unused {
                // still there: the next sweep tries again
                let _ = std::fs::remove_file(entry.path());
            }
        }
        Ok(())
    }
}

fn write(dir: &Path, digest: &Digest, picture: &[u8]) -> io::Result<()> {
    let path = dir.join(to_hex(digest));
    // the length: a power cut can leave a truncated file
    if !std::fs::metadata(&path).is_ok_and(|m| m.len() == picture.len() as u64) {
        // a factory reset deletes the folder while the server runs
        std::fs::create_dir_all(dir)?;
        write_atomic(&path, picture)?;
    }
    Ok(())
}

/// `CoverStore::write` for a picture of an older Auris, while the store is being
/// converted.
pub(crate) fn keep(dir: &Path, picture: &[u8]) -> auris_store::Result<Digest> {
    let digest = digest_of(picture);
    write(dir, &digest, picture).map_err(|e| match e.kind() {
        io::ErrorKind::StorageFull => StoreError::DiskFull(e.to_string()),
        _ => StoreError::Io(e.to_string()),
    })?;
    Ok(digest)
}

pub(crate) fn digest_of(picture: &[u8]) -> Digest {
    Sha256::digest(picture).into()
}

/// Moves the pictures of an older Auris to files in the background, if the store
/// has some. Stops when the library is dropped.
pub(crate) fn move_old(covers: &Arc<CoverStore>) {
    if !covers.store.old_pictures().is_some_and(|old| old.waiting()) {
        return;
    }
    let covers = Arc::downgrade(covers);
    std::thread::spawn(move || {
        let some = |covers: &CoverStore| match covers.store.old_pictures() {
            Some(old) => old.move_some(&mut |pictures| covers.import(pictures)),
            None => Ok(false),
        };
        // runs at each start: a panic that stopped Auris would come back (#1129)
        let moved = contain(|| {
            while let Some(covers) = covers.upgrade() {
                // the store logs its errors
                if !some(&covers).unwrap_or(false) {
                    break;
                }
            }
        });
        if let Err(e) = moved {
            tracing::warn!("library: moving the covers stopped, next try at the next start: {e}");
        }
    });
}

/// The next scan writes it again.
fn remove_damaged(path: &Path) {
    tracing::warn!("damaged cover {}: removed", path.display());
    let _ = std::fs::remove_file(path);
}
