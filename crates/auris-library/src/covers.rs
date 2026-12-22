//! Cover images: one file per distinct picture in `library-covers/`, named by
//! its sha256. The index only holds the digest of the picture of each track:
//! sled keeps every large value it has read or written in memory (#935).

use std::collections::HashSet;
use std::path::{Path, PathBuf};
use std::sync::Mutex;

use auris_core::{MutexExt, Result, to_hex, write_atomic};
use sha2::{Digest, Sha256};

use crate::migrate::INDEX_DIR;
use crate::{TREE_COVERS, se};

pub(crate) const COVERS_DIR: &str = "library-covers";
/// Track id -> sha256 of its picture. Not `covers`: an older Auris would serve
/// the digest as an image.
const TREE_COVER_REFS: &str = "cover_refs";

pub(crate) struct CoverStore {
    pub(crate) db: sled::Db,
    index_dir: PathBuf,
    dir: PathBuf,
    refs: sled::Tree,
    /// Pictures an older Auris stored in the index. Empty, unless they could
    /// not be moved out (see `migrate`).
    inline: sled::Tree,
    /// Held from the file to its reference, so that `sweep` sees both or none.
    writing: Mutex<()>,
}

impl CoverStore {
    pub(crate) fn open(data_dir: &Path, db: &sled::Db) -> Result<Self> {
        let dir = data_dir.join(COVERS_DIR);
        std::fs::create_dir_all(&dir)?;
        Ok(CoverStore {
            db: db.clone(),
            index_dir: data_dir.join(INDEX_DIR),
            dir,
            refs: db.open_tree(TREE_COVER_REFS).map_err(se)?,
            inline: db.open_tree(TREE_COVERS).map_err(se)?,
            writing: Mutex::new(()),
        })
    }

    fn file(&self, digest: &[u8]) -> PathBuf {
        self.dir.join(to_hex(digest))
    }

    pub(crate) fn get(&self, track_id: &str) -> Option<Vec<u8>> {
        let Some(digest) = self.refs.get(track_id).ok()? else {
            return self.inline.get(track_id).ok()?.map(|v| v.to_vec());
        };
        let path = self.file(&digest);
        let bytes = std::fs::read(&path).ok()?;
        if Sha256::digest(&bytes)[..] != digest[..] {
            tracing::warn!("damaged cover {}: removed", path.display());
            // the next scan writes it again
            let _ = std::fs::remove_file(&path);
            return None;
        }
        Some(bytes)
    }

    /// Whether `get` has a picture to read, without reading it.
    pub(crate) fn has(&self, track_id: &str) -> bool {
        match self.refs.get(track_id) {
            Ok(Some(digest)) => self.file(&digest).is_file(),
            Ok(None) => self.inline.contains_key(track_id).unwrap_or(false),
            Err(_) => false,
        }
    }

    /// Stores (or replaces) the picture of a track.
    pub(crate) fn put(&self, track_id: &str, bytes: &[u8]) -> Result<()> {
        let _writing = self.writing.lock_or_recover();
        self.store(track_id.as_bytes(), bytes)
    }

    /// `put` for a picture of the old index: one stored since then wins.
    pub(crate) fn import(&self, track_id: &[u8], bytes: &[u8]) -> Result<()> {
        let _writing = self.writing.lock_or_recover();
        if self.refs.contains_key(track_id).map_err(se)? {
            return Ok(());
        }
        self.store(track_id, bytes)
    }

    fn store(&self, track_id: &[u8], bytes: &[u8]) -> Result<()> {
        let digest = Sha256::digest(bytes);
        let path = self.file(&digest);
        // the length: a power cut can leave a truncated file
        if !std::fs::metadata(&path).is_ok_and(|m| m.len() == bytes.len() as u64) {
            write_atomic(&path, bytes)?;
        }
        if self.refs.get(track_id).map_err(se)?.as_deref() != Some(&digest[..]) {
            self.refs.insert(track_id, &digest[..]).map_err(se)?;
        }
        Ok(())
    }

    /// Drops the picture of a track; `settle` removes the file once unused.
    pub(crate) fn forget(&self, track_id: &str) -> Result<()> {
        self.refs.remove(track_id).map_err(se)?;
        self.inline.remove(track_id).map_err(se)?;
        Ok(())
    }

    /// End of a batch of changes: index on disk, then pictures without a track
    /// removed. In that order, a kill leaves a file too many, never one less.
    pub(crate) fn settle(&self) -> Result<()> {
        self.flush()?;
        self.sweep()
    }

    /// Puts the whole index on disk.
    pub(crate) fn flush(&self) -> Result<()> {
        flush(&self.db, &self.index_dir)
    }

    fn sweep(&self) -> Result<()> {
        let _writing = self.writing.lock_or_recover();
        let used = self
            .refs
            .iter()
            .values()
            .map(|digest| digest.map(|d| to_hex(&d)))
            .collect::<sled::Result<HashSet<String>>>()
            .map_err(se)?;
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

/// `Db::flush` alone does not survive a power cut on Linux: sled 0.34 only
/// calls `sync_file_range` there.
pub(crate) fn flush(db: &sled::Db, index_dir: &Path) -> Result<()> {
    db.flush().map_err(se)?;
    let file = std::fs::OpenOptions::new()
        .write(true)
        .open(index_dir.join("db"))?;
    Ok(file.sync_all()?)
}
