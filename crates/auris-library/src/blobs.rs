//! The records too large for the main file of the index, such as a playlist of
//! 4,000 tracks: sled 0.34 writes each one to its own file in `blobs`, never
//! syncs it, and leaves some behind for good. So each file is synced once, not
//! at every change (#1160).

use std::collections::HashSet;
use std::ffi::OsString;
use std::io;
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::time::Duration;

use auris_core::{MutexExt, Result};

/// Age from which a file found at the start is on disk: every system writes its
/// files within a minute.
const SETTLED: Duration = Duration::from_secs(600);

/// Name and length: sled never changes a finished file, but one can be seen
/// while it is written.
type Blob = (OsString, u64);

pub(crate) struct Blobs {
    index_dir: PathBuf,
    synced: Mutex<HashSet<Blob>>,
}

impl Blobs {
    /// `index_dir` is the folder of an open index. A recent file may come from an
    /// Auris killed before its sync: it is left to the first `sync`.
    pub(crate) fn open(index_dir: &Path) -> Self {
        let dir = std::fs::read_dir(index_dir.join("blobs"));
        let settled = dir.into_iter().flatten().flatten().filter_map(|entry| {
            let meta = entry.metadata().ok()?;
            let age = meta.modified().ok()?.elapsed().ok()?;
            (age > SETTLED).then(|| (entry.file_name(), meta.len()))
        });
        Blobs {
            index_dir: index_dir.to_path_buf(),
            synced: Mutex::new(settled.collect()),
        }
    }

    /// Puts the main file on disk, then the large records that are not yet.
    /// Returns how many of these it wrote.
    pub(crate) fn sync(&self) -> Result<usize> {
        sync_file(&self.index_dir.join("db"))?;
        let mut found = HashSet::new();
        let mut written = 0;
        for entry in std::fs::read_dir(self.index_dir.join("blobs"))? {
            let entry = entry?;
            let path = entry.path();
            let blob = match entry.metadata() {
                Ok(meta) => (entry.file_name(), meta.len()),
                // sled replaced it meanwhile
                Err(_) if !path.exists() => continue,
                Err(e) => return Err(e.into()),
            };
            // not locked during a sync: a slow disk would add up the waits
            if !self.synced.lock_or_recover().contains(&blob) {
                match sync_file(&path) {
                    Err(_) if !path.exists() => continue,
                    synced => synced?,
                }
                written += 1;
                self.synced.lock_or_recover().insert(blob.clone());
            }
            found.insert(blob);
        }
        self.synced.lock_or_recover().retain(|b| found.contains(b));
        Ok(written)
    }
}

fn sync_file(path: &Path) -> io::Result<()> {
    let file = std::fs::OpenOptions::new().write(true).open(path)?;
    file.sync_all()
}

#[cfg(test)]
mod tests {
    use std::time::SystemTime;

    use super::*;
    use crate::disk::{Index, open_db};

    /// Over a quarter of a segment of sled, so in a file of its own.
    fn large(byte: u8) -> Vec<u8> {
        vec![byte; 300_000]
    }

    fn files(index_dir: &Path) -> Vec<PathBuf> {
        let dir = std::fs::read_dir(index_dir.join("blobs")).unwrap();
        dir.map(|entry| entry.unwrap().path()).collect()
    }

    fn change(file: &Path, change: impl FnOnce(&std::fs::File)) {
        let file = std::fs::OpenOptions::new().write(true).open(file);
        change(&file.unwrap());
    }

    #[test]
    fn a_large_record_is_synced_once_1160() {
        let dir = std::env::temp_dir().join(format!("auris-blobs-{}", uuid::Uuid::new_v4()));
        let index = Index::new(open_db(&dir).unwrap(), &dir, Box::new(|| None));
        let tree = index.open_tree("t").unwrap();
        let blobs = index.blobs();

        // a change of the user syncs its own large record, and no older one
        tree.save([("large", Some(large(1)))]).unwrap();
        assert!(!files(&dir).is_empty());
        assert_eq!(blobs.sync().unwrap(), 0);
        tree.save([("small", Some(vec![1]))]).unwrap();
        assert_eq!(blobs.sync().unwrap(), 0);

        // one that a scan left pending goes with the next sync
        let known = files(&dir);
        index
            .open_tree("scan")
            .unwrap()
            .insert("x", large(2))
            .unwrap();
        index.flush().unwrap();
        let new = files(&dir).iter().filter(|f| !known.contains(f)).count();
        assert!(new > 0);
        assert_eq!(blobs.sync().unwrap(), new);
        assert_eq!(blobs.sync().unwrap(), 0);

        // one seen while it was written is synced again
        let all = files(&dir);
        change(&all[0], |f| f.set_len(400_000).unwrap());
        assert_eq!(blobs.sync().unwrap(), 1);

        // after a start: the recent ones once, the old ones never
        assert_eq!(Blobs::open(&dir).sync().unwrap(), all.len());
        let old = SystemTime::now() - 2 * SETTLED;
        all.iter()
            .for_each(|f| change(f, |f| f.set_modified(old).unwrap()));
        assert_eq!(Blobs::open(&dir).sync().unwrap(), 0);

        // the ones sled removed are forgotten
        std::fs::remove_file(&all[0]).unwrap();
        assert_eq!(blobs.sync().unwrap(), 0);
        assert_eq!(blobs.synced.lock_or_recover().len(), all.len() - 1);

        drop((tree, index));
        let _ = std::fs::remove_dir_all(&dir);
    }
}
