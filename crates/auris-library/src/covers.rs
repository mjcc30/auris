//! Cover images: one file per distinct picture in `library-covers/`, named by
//! its sha256. The index only holds the digest of the picture of each track:
//! sled keeps every large value it has read or written in memory (#935).

use std::collections::HashSet;
use std::io::{self, Cursor, Read, Seek, SeekFrom};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, OnceLock, mpsc};
use std::time::Duration;

use auris_core::{AurisError, MutexExt, Result, contain, to_hex, write_atomic};
use sha2::{Digest, Sha256};

use crate::blobs::Blobs;
use crate::disk::{Index, Tree};
use crate::migrate::Counting;
use crate::{TREE_COVERS, se};

pub(crate) const COVERS_DIR: &str = "library-covers";
/// Track id -> sha256 of its picture. Not `covers`: an older Auris would serve
/// the digest as an image.
const TREE_COVER_REFS: &str = "cover_refs";
/// Time left to the disk at the end of a scan or of a copy.
pub(crate) const FLUSH_LIMIT: Duration = Duration::from_secs(60);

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

pub(crate) struct CoverStore {
    pub(crate) db: Index,
    dir: PathBuf,
    /// Created by the first write, see `open`.
    refs: OnceLock<Tree>,
    /// Pictures an older Auris stored in the index. Empty, unless they could
    /// not be moved out (see `migrate`).
    inline: Tree,
    /// Held from the file to its reference, so that `sweep` sees both or none.
    writing: Mutex<()>,
    pub(crate) counting: Mutex<Counting>,
    /// Held while the albums and artists of a track change, see `groups`.
    pub(crate) grouping: Mutex<()>,
    /// Held from the reading of what the user keeps (favorites, pins, playlists,
    /// ratings, share links) to its writing: apps send one request per selected
    /// song, all at once (#1086). `regroup` takes it after `grouping`; nothing
    /// takes them the other way round.
    pub(crate) keeping: Mutex<()>,
    /// Held from the reading of the history to its writing on disk: an app back
    /// online sends its plays all at once.
    pub(crate) history_writing: Mutex<()>,
    /// The same for the skips, apart: "next" must not wait for the disk.
    pub(crate) skips_writing: Mutex<()>,
    /// The same for the chosen matches, see `match_overrides`.
    pub(crate) choices_writing: Arc<Mutex<()>>,
    /// Sources of the `config.toml` a restore has put back: the next start reads
    /// it. Taken after `grouping`, see `relink`.
    pub(crate) next_sources: Mutex<HashSet<String>>,
}

impl CoverStore {
    pub(crate) fn open(data_dir: &Path, db: &Index) -> Result<Self> {
        let dir = data_dir.join(COVERS_DIR);
        std::fs::create_dir_all(&dir)?;
        let store = CoverStore {
            db: db.clone(),
            dir,
            refs: OnceLock::new(),
            inline: db.open_tree(TREE_COVERS).map_err(se)?,
            writing: Mutex::new(()),
            counting: Mutex::default(),
            grouping: Mutex::new(()),
            keeping: Mutex::new(()),
            history_writing: Mutex::new(()),
            skips_writing: Mutex::new(()),
            choices_writing: Arc::default(),
            next_sources: Mutex::default(),
        };
        // An index that still has its pictures may be on a full disk, and a
        // single write makes sled move whole segments: opening writes nothing.
        let known = db
            .tree_names()
            .iter()
            .any(|t| t == TREE_COVER_REFS.as_bytes());
        if known || store.inline.is_empty() {
            store.refs()?;
        }
        Ok(store)
    }

    fn refs(&self) -> Result<&Tree> {
        if let Some(refs) = self.refs.get() {
            return Ok(refs);
        }
        let refs = self.db.open_tree(TREE_COVER_REFS).map_err(se)?;
        Ok(self.refs.get_or_init(|| refs))
    }

    fn digest(&self, track_id: &[u8]) -> sled::Result<Option<sled::IVec>> {
        self.refs.get().map_or(Ok(None), |refs| refs.get(track_id))
    }

    fn file(&self, digest: &[u8]) -> PathBuf {
        self.dir.join(to_hex(digest))
    }

    pub(crate) fn get(&self, track_id: &str) -> Option<Vec<u8>> {
        let Some(digest) = self.digest(track_id.as_bytes()).ok()? else {
            return self.inline.get(track_id).ok()?.map(|v| v.to_vec());
        };
        let path = self.file(&digest);
        let bytes = std::fs::read(&path).ok()?;
        if Sha256::digest(&bytes)[..] != digest[..] {
            remove_damaged(&path);
            return None;
        }
        Some(bytes)
    }

    /// `most` bytes of the picture from `offset`, without the rest in memory. The
    /// first part checks the whole file, as `get` does.
    pub(crate) fn part(&self, track_id: &str, offset: u64, most: usize) -> Option<CoverPart> {
        let Some(digest) = self.digest(track_id.as_bytes()).ok()? else {
            let bytes = self.inline.get(track_id).ok()??;
            return CoverPart::read(Cursor::new(bytes), offset, most).ok();
        };
        let path = self.file(&digest);
        let mut file = std::fs::File::open(&path).ok()?;
        if offset == 0 {
            let mut found = Sha256::new();
            io::copy(&mut file, &mut found).ok()?;
            if found.finalize()[..] != digest[..] {
                remove_damaged(&path);
                return None;
            }
        }
        CoverPart::read(file, offset, most).ok()
    }

    /// Whether `get` has a picture to read, without reading it.
    pub(crate) fn has(&self, track_id: &str) -> bool {
        match self.digest(track_id.as_bytes()) {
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
        if self.digest(track_id).map_err(se)?.is_some() {
            return Ok(());
        }
        self.store(track_id, bytes)
    }

    fn store(&self, track_id: &[u8], bytes: &[u8]) -> Result<()> {
        // before the file: it takes room too
        self.db.check().map_err(se)?;
        let digest = Sha256::digest(bytes);
        let path = self.file(&digest);
        // the length: a power cut can leave a truncated file
        if !std::fs::metadata(&path).is_ok_and(|m| m.len() == bytes.len() as u64) {
            // a factory reset deletes the folder while the server runs
            std::fs::create_dir_all(&self.dir)?;
            write_atomic(&path, bytes)?;
        }
        if self.digest(track_id).map_err(se)?.as_deref() != Some(&digest[..]) {
            self.refs()?.insert(track_id, &digest[..]).map_err(se)?;
        }
        Ok(())
    }

    /// Drops the picture of a track; `settle` removes the file once unused.
    pub(crate) fn forget(&self, track_id: &str) -> Result<()> {
        if let Some(refs) = self.refs.get() {
            refs.remove(track_id).map_err(se)?;
        }
        self.inline.remove(track_id).map_err(se)?;
        Ok(())
    }

    /// End of a batch of changes: index on disk, then pictures without a track
    /// removed. In that order, a kill leaves a file too many, never one less.
    pub(crate) fn settle(&self) -> Result<()> {
        self.flush(FLUSH_LIMIT)?;
        self.sweep()
    }

    /// Puts the whole index on disk.
    pub(crate) fn flush(&self, limit: Duration) -> Result<()> {
        flush(&self.db, self.db.blobs(), limit)
    }

    fn sweep(&self) -> Result<()> {
        let _writing = self.writing.lock_or_recover();
        let used = self
            .refs
            .get()
            .into_iter()
            .flat_map(|refs| refs.iter().values())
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

/// The next scan writes it again.
fn remove_damaged(path: &Path) {
    tracing::warn!("damaged cover {}: removed", path.display());
    let _ = std::fs::remove_file(path);
}

/// Puts the whole index of a tree on disk. `flush` of sled alone does not
/// survive a power cut on Linux: sled 0.34 only calls `sync_file_range` there.
/// It also never returns once a full disk has stopped sled's own thread, hence
/// the limit.
pub(crate) fn flush(tree: &sled::Tree, blobs: &Arc<Blobs>, limit: Duration) -> Result<()> {
    let (tree, blobs) = (tree.clone(), blobs.clone());
    within(limit, move || {
        tree.flush().map_err(se)?;
        blobs.sync().map(|_| ())
    })
}

/// Runs `f` in a thread, left behind if it takes longer than `limit`.
pub(crate) fn within(
    limit: Duration,
    f: impl FnOnce() -> Result<()> + Send + 'static,
) -> Result<()> {
    let (done, result) = mpsc::channel();
    std::thread::spawn(move || done.send(contain(f).unwrap_or_else(Err)));
    result.recv_timeout(limit).unwrap_or_else(|_| {
        Err(AurisError::other(format!(
            "the disk did not answer in {} s, is it full?",
            limit.as_secs()
        )))
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_flush_that_never_ends_is_an_error_935() {
        let (_never, wait) = mpsc::channel::<()>();
        let stuck = move || {
            let _ = wait.recv();
            Ok(())
        };
        assert!(within(Duration::from_millis(50), stuck).is_err());
        assert!(within(FLUSH_LIMIT, || Ok(())).is_ok());
        assert!(within(FLUSH_LIMIT, || Err(AurisError::other("x"))).is_err());
    }
}
