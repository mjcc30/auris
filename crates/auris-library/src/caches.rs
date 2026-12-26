//! Data cached next to the index: artist biographies, track loudness, covers.

use auris_core::{AurisError, Result, Track};

use crate::covers::CoverPart;
use crate::{Library, TREE_ALBUM_BY_KEY, TREE_BIOS, TREE_LUFS, dec, enc, se};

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
        self.covers.get(track_id)
    }

    /// A part of the picture of a track or, when it has none, of its album.
    pub fn cover_part(&self, t: &Track, offset: u64, most: usize) -> Option<CoverPart> {
        self.covers.part(&t.id, offset, most).or_else(|| {
            // the tracks without tags are no album
            if t.album == "Album inconnu" {
                return None;
            }
            let album = self.id_by_key(TREE_ALBUM_BY_KEY, &t.album_key)?;
            let id = self.cover_track_id(&album)?;
            self.covers.part(&id, offset, most)
        })
    }

    /// Whether a cover image is actually stored for this track (#372):
    /// existence check, without loading the bytes.
    pub fn has_cover_stored(&self, track_id: &str) -> bool {
        self.covers.has(track_id)
    }

    /// Stores (or replaces) the cover image of a track.
    pub fn put_cover(&self, track_id: &str, bytes: &[u8]) -> Result<()> {
        self.covers.put(track_id, bytes)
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
