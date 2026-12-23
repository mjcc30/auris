//! Local memory of the copy chosen for a Spotify track (#832): sled tree
//! `match_overrides`, `spotify:track:<id>` -> URI of the chosen copy. The
//! library hands it to the sources, which read it before any search.

use auris_core::{MatchOverrides, Result};

use crate::disk::{Index, Tree};
use crate::se;

pub(crate) const TREE_MATCH_OVERRIDES: &str = "match_overrides";

pub(crate) struct SledMatchOverrides(Tree);

impl SledMatchOverrides {
    pub(crate) fn open(db: &Index) -> Result<Self> {
        db.open_tree(TREE_MATCH_OVERRIDES).map(Self).map_err(se)
    }
}

impl MatchOverrides for SledMatchOverrides {
    fn get(&self, key: &str) -> Option<String> {
        let bytes = self.0.get(key).ok()??;
        String::from_utf8(bytes.to_vec()).ok()
    }

    fn set(&self, key: &str, chosen: &str) -> Result<()> {
        self.0.insert(key, chosen.as_bytes()).map_err(se)?;
        self.0.flush().map_err(se)?;
        Ok(())
    }

    fn remove(&self, key: &str) -> Result<bool> {
        let gone = self.0.remove(key).map_err(se)?.is_some();
        self.0.flush().map_err(se)?;
        Ok(gone)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const KEY: &str = "spotify:track:4cOdK2wGLETKBW3PvgPWqT";

    #[test]
    fn a_choice_is_kept_replaced_and_forgotten_832() {
        let db = sled::Config::new().temporary(true).open().unwrap();
        let db = Index::new(db, Box::new(|| None));
        let store = SledMatchOverrides::open(&db).unwrap();
        assert_eq!(store.get(KEY), None);
        store.set(KEY, "src://yt/video/a").unwrap();
        store.set(KEY, "src://yt/video/b").unwrap();
        assert_eq!(store.get(KEY).as_deref(), Some("src://yt/video/b"));
        assert!(store.remove(KEY).unwrap());
        assert!(!store.remove(KEY).unwrap(), "nothing left to forget");
        assert_eq!(store.get(KEY), None);
    }

    #[test]
    fn a_choice_survives_a_restart_832() {
        let dir = std::env::temp_dir().join(format!(
            "auris-match-overrides-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        {
            let db = Index::new(sled::open(&dir).unwrap(), Box::new(|| None));
            SledMatchOverrides::open(&db)
                .unwrap()
                .set(KEY, "src://ar/file/x/y.flac")
                .unwrap();
        }
        let db = Index::new(sled::open(&dir).unwrap(), Box::new(|| None));
        let store = SledMatchOverrides::open(&db).unwrap();
        assert_eq!(store.get(KEY).as_deref(), Some("src://ar/file/x/y.flac"));
        drop(store);
        drop(db);
        let _ = std::fs::remove_dir_all(&dir);
    }
}
