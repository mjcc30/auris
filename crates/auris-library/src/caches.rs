//! Data cached next to the index: artist biographies, track loudness, covers.

use auris_core::{AurisError, Result};

use crate::{Library, TREE_BIOS, TREE_COVERS, TREE_LUFS, dec, enc, se};

impl Library {
    /// Cached biography for an artist key (None = not cached).
    pub fn bio_get(&self, artist_key: &str) -> Option<String> {
        self.tree(TREE_BIOS)
            .get(artist_key.as_bytes())
            .ok()?
            .and_then(|v| String::from_utf8(v.to_vec()).ok())
    }

    /// Caches the biography of an artist key.
    pub fn bio_set(&self, artist_key: &str, text: &str) -> Result<()> {
        self.tree(TREE_BIOS)
            .insert(artist_key.as_bytes(), text.as_bytes())
            .map_err(se)?;
        Ok(())
    }

    /// Cached integrated loudness (LUFS) for a track (None = not measured).
    pub fn loudness_get(&self, track_id: &str) -> Option<f64> {
        self.tree(TREE_LUFS)
            .get(track_id.as_bytes())
            .ok()?
            .and_then(|v| dec::<f64>(&v).ok())
    }

    /// Caches the loudness of a track.
    pub fn loudness_set(&self, track_id: &str, lufs: f64) -> Result<()> {
        self.tree(TREE_LUFS)
            .insert(
                track_id.as_bytes(),
                enc(&lufs).map_err(|e| AurisError::Storage(e.to_string()))?,
            )
            .map_err(se)?;
        Ok(())
    }

    /// Number of tracks whose loudness is cached.
    pub fn loudness_count(&self) -> usize {
        self.tree(TREE_LUFS).len()
    }

    pub fn cover(&self, track_id: &str) -> Option<Vec<u8>> {
        self.tree(TREE_COVERS)
            .get(track_id.as_bytes())
            .ok()?
            .map(|v| v.to_vec())
    }

    /// Whether a cover image is actually stored for this track (#372):
    /// key-existence check on the covers tree, without loading the bytes.
    pub fn has_cover_stored(&self, track_id: &str) -> bool {
        self.tree(TREE_COVERS)
            .get(track_id.as_bytes())
            .map(|v| v.is_some())
            .unwrap_or(false)
    }

    /// Stores (or replaces) the cover image of a track.
    pub fn put_cover(&self, track_id: &str, bytes: &[u8]) -> Result<()> {
        self.tree(TREE_COVERS)
            .insert(track_id.as_bytes(), bytes)
            .map_err(se)?;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;

    use auris_sources::SourcesManager;

    use super::*;

    #[test]
    fn pochette_stockee_test_existence() {
        let nanos = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let dir =
            std::env::temp_dir().join(format!("auris-lib-cover-{}-{nanos}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let sources = Arc::new(SourcesManager::new(vec![]).unwrap());
        let lib = Library::open(&dir, sources).unwrap();
        assert!(!lib.has_cover_stored("t1"));
        lib.put_cover("t1", b"png").unwrap();
        assert!(lib.has_cover_stored("t1"));
        assert_eq!(lib.cover("t1").as_deref(), Some(&b"png"[..]));
        let _ = std::fs::remove_dir_all(&dir);
    }
}
