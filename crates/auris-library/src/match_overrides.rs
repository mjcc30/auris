//! Local memory of the copy chosen for a Spotify track (#832): sled tree
//! `match_overrides`, `spotify:track:<id>` -> URI of the chosen copy. The
//! library hands it to the sources, which read it before any search.

use std::sync::{Arc, Mutex, MutexGuard};

use auris_core::{MatchOverrides, MutexExt, Result};

use crate::disk::{Index, Tree, waiting};
use crate::se;

pub(crate) const TREE_MATCH_OVERRIDES: &str = "match_overrides";

pub(crate) struct SledMatchOverrides {
    tree: Tree,
    /// `choices_writing` of the `CoverStore`.
    writing: Arc<Mutex<()>>,
}

impl SledMatchOverrides {
    pub(crate) fn open(db: &Index, writing: Arc<Mutex<()>>) -> Result<Self> {
        Ok(SledMatchOverrides {
            tree: db.open_tree(TREE_MATCH_OVERRIDES).map_err(se)?,
            writing,
        })
    }

    fn lock(&self) -> MutexGuard<'_, ()> {
        waiting(|| self.writing.lock_or_recover())
    }
}

impl MatchOverrides for SledMatchOverrides {
    fn get(&self, key: &str) -> Option<String> {
        let bytes = self.tree.get(key).ok()??;
        String::from_utf8(bytes.to_vec()).ok()
    }

    fn set(&self, key: &str, chosen: &str) -> Result<()> {
        let _writing = self.lock();
        self.tree.save([(key, Some(chosen.into()))])
    }

    fn remove(&self, key: &str) -> Result<bool> {
        let _writing = self.lock();
        if !self.tree.contains_key(key).map_err(se)? {
            return Ok(false);
        }
        self.tree.save([(key, None)])?;
        Ok(true)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const KEY: &str = "spotify:track:4cOdK2wGLETKBW3PvgPWqT";

    fn folder() -> std::path::PathBuf {
        std::env::temp_dir().join(format!("auris-match-overrides-{}", uuid::Uuid::new_v4()))
    }

    fn open(dir: &std::path::Path) -> Index {
        Index::new(sled::open(dir).unwrap(), dir, Box::new(|| None))
    }

    #[test]
    fn a_choice_is_kept_replaced_and_forgotten_832() {
        let dir = folder();
        let db = open(&dir);
        let store = SledMatchOverrides::open(&db, Arc::default()).unwrap();
        assert_eq!(store.get(KEY), None);
        store.set(KEY, "src://yt/video/a").unwrap();
        store.set(KEY, "src://yt/video/b").unwrap();
        assert_eq!(store.get(KEY).as_deref(), Some("src://yt/video/b"));
        assert!(store.remove(KEY).unwrap());
        assert!(!store.remove(KEY).unwrap(), "nothing left to forget");
        assert_eq!(store.get(KEY), None);
        drop(store);
        drop(db);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_choice_survives_a_restart_832() {
        let dir = folder();
        {
            let db = open(&dir);
            SledMatchOverrides::open(&db, Arc::default())
                .unwrap()
                .set(KEY, "src://ar/file/x/y.flac")
                .unwrap();
        }
        let db = open(&dir);
        let store = SledMatchOverrides::open(&db, Arc::default()).unwrap();
        assert_eq!(store.get(KEY).as_deref(), Some("src://ar/file/x/y.flac"));
        drop(store);
        drop(db);
        let _ = std::fs::remove_dir_all(&dir);
    }
}
