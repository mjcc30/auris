//! Local memory of the copy chosen for a Spotify track (#832):
//! `spotify:track:<id>` -> URI of the chosen copy. The library hands it to the
//! sources, which read it before any search.

use std::sync::Arc;

use auris_core::{MatchOverrides, Result};
use auris_store::Store;

use crate::store::change;

pub(crate) struct StoredChoices(pub(crate) Arc<dyn Store>);

impl MatchOverrides for StoredChoices {
    fn get(&self, key: &str) -> Option<String> {
        self.0.view().ok()?.match_choice(key).ok()?
    }

    fn set(&self, key: &str, chosen: &str) -> Result<()> {
        change(&*self.0, |c| {
            c.set_match_choice(key, Some(chosen))?;
            Ok(())
        })
    }

    fn remove(&self, key: &str) -> Result<bool> {
        change(&*self.0, |c| Ok(c.set_match_choice(key, None)?))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const KEY: &str = "spotify:track:4cOdK2wGLETKBW3PvgPWqT";

    fn folder() -> std::path::PathBuf {
        std::env::temp_dir().join(format!("auris-match-overrides-{}", uuid::Uuid::new_v4()))
    }

    fn open(dir: &std::path::Path) -> StoredChoices {
        // the previous one of the test may still be closing
        for _ in 0..100 {
            if let Ok(store) = auris_store::open_sled(dir, None) {
                return StoredChoices(store.into());
            }
            std::thread::sleep(std::time::Duration::from_millis(50));
        }
        StoredChoices(auris_store::open_sled(dir, None).unwrap().into())
    }

    #[test]
    fn a_choice_is_kept_replaced_and_forgotten_832() {
        let dir = folder();
        let store = open(&dir);
        assert_eq!(store.get(KEY), None);
        store.set(KEY, "src://yt/video/a").unwrap();
        store.set(KEY, "src://yt/video/b").unwrap();
        assert_eq!(store.get(KEY).as_deref(), Some("src://yt/video/b"));
        assert!(store.remove(KEY).unwrap());
        assert!(!store.remove(KEY).unwrap(), "nothing left to forget");
        assert_eq!(store.get(KEY), None);
        drop(store);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_choice_survives_a_restart_832() {
        let dir = folder();
        open(&dir).set(KEY, "src://ar/file/x/y.flac").unwrap();
        let store = open(&dir);
        assert_eq!(store.get(KEY).as_deref(), Some("src://ar/file/x/y.flac"));
        drop(store);
        let _ = std::fs::remove_dir_all(&dir);
    }
}
