//! Music library: index (kept by `auris-store`), source scanning,
//! album/artist aggregation, simple full-text search, covers.

use std::collections::HashMap;
use std::path::Path;
use std::sync::{Arc, Mutex};

use auris_core::{
    Album, Artist, AurisError, DecadeFacet, GenreFacet, MatchOverrides, MutexExt, Result, Track,
};
use auris_sources::SourcesManager;
use auris_store::Store;

use crate::store::known;

mod app_queue;
mod bookmarks;
mod browse;
mod caches;
mod changes;
mod covers;
mod depths;
mod favorites;
mod groups;
mod history;
mod index;
mod match_overrides;
mod playlists;
mod probe;
mod ratings;
mod relink;
mod restore;
mod scan;
mod search;
mod shares;
mod smart;
mod store;
mod walk;
pub use changes::LibraryChanges;
pub use covers::CoverPart;
pub use playlists::Songs;
pub use restore::{
    Entries, OLD_CONFIG, PENDING_RESTORE, Restored, UserBackup, remove_pending, undo_config,
};
pub use scan::{ScanPhase, ScanStatus};
pub use search::SEARCH_CAP;
pub use smart::eval_smart_tracks;

/// `sqlite` keeps the library in SQLite, converted from sled at the first start
/// that has it. Not set: sled. It goes away once SQLite is the default (#1166).
const STORE_VAR: &str = "AURIS_LIBRARY_STORE";

/// Memoization of aggregated lists: avoids re-reading/sorting/decoding the whole
/// index on every UI request (16k tracks = several tens of ms, felt as
/// a long load on every navigation). Invalidated on any mutation.
#[derive(Default)]
struct Memos {
    tracks: Option<(std::time::Instant, Arc<Vec<Track>>)>,
    albums: Option<(std::time::Instant, Arc<Vec<Album>>)>,
    artists: Option<(std::time::Instant, Arc<Vec<Artist>>)>,
    genres: Option<(std::time::Instant, Arc<Vec<GenreFacet>>)>,
    decades: Option<(std::time::Instant, Arc<Vec<DecadeFacet>>)>,
}

pub struct Library {
    store: Arc<dyn Store>,
    covers: Arc<covers::CoverStore>,
    sources: Arc<SourcesManager>,
    scan_status: Arc<Mutex<ScanStatus>>,
    memo: Arc<Mutex<Memos>>,
    changes: changes::Changes,
    /// Owns the `match_overrides` store handed (weakly) to the sources (#832):
    /// dropping the library releases the lock on the data dir.
    _match_overrides: Arc<dyn MatchOverrides>,
}

fn enc<T: serde::Serialize>(v: &T) -> Result<Vec<u8>> {
    serde_json::to_vec(v).map_err(|e| AurisError::Storage(e.to_string()))
}

impl Library {
    /// Opens (or creates) the library in `data_dir`.
    pub fn open(data_dir: &Path, sources: Arc<SourcesManager>) -> Result<Self> {
        let wanted = std::env::var(STORE_VAR).unwrap_or_default();
        let store = match wanted.as_str() {
            "sqlite" => auris_store::open_library(data_dir, &mut |picture| {
                covers::keep(&data_dir.join(covers::COVERS_DIR), picture)
            })?,
            _ => {
                if !wanted.is_empty() {
                    tracing::warn!("{STORE_VAR}={wanted} is unknown: the library stays on sled");
                }
                auris_store::open_sled(data_dir, None)?
            }
        };
        Self::on(store, data_dir, sources)
    }

    fn on(store: Box<dyn Store>, data_dir: &Path, sources: Arc<SourcesManager>) -> Result<Self> {
        let store: Arc<dyn Store> = store.into();
        let covers = Arc::new(covers::CoverStore::open(data_dir, store.clone())?);
        let choices: Arc<dyn MatchOverrides> =
            Arc::new(match_overrides::StoredChoices(store.clone()));
        sources.set_match_overrides(&choices);
        covers::move_old(&covers);
        let memo = Arc::new(Mutex::new(Memos::default()));
        groups::spawn(&covers, &memo)?;
        depths::spawn(&covers, &sources, &memo);
        Ok(Library {
            store,
            covers,
            sources,
            scan_status: Arc::new(Mutex::new(ScanStatus::default())),
            memo,
            changes: Default::default(),
            _match_overrides: choices,
        })
    }

    /// Factory reset: the next start finds an empty library. A scan in progress
    /// stores nothing more.
    pub fn reset(&self) -> Result<()> {
        self.covers.reset()?;
        self.invalidate();
        Ok(())
    }

    /// Invalidates all memos (index mutation: upsert, scan, purge…).
    pub fn invalidate(&self) {
        *self.memo.lock_or_recover() = Memos::default();
    }

    /// Call it before the process ends. Every change is on the disk already; an
    /// orderly stop is told to the move of the pictures of an older Auris.
    pub fn flush(&self) -> Result<()> {
        if let Some(old) = self.store.old_pictures() {
            old.stop()?;
        }
        Ok(())
    }

    /// Track whose picture stands for an album or an artist. Only reads their
    /// entry: a sync asks for hundreds of them.
    pub fn cover_track_id(&self, album_or_artist_id: &str) -> Option<String> {
        self.read(|v| {
            if let Some(album) = known(v.album(album_or_artist_id))? {
                return Ok(album.cover_track_id);
            }
            let artist = known(v.artist(album_or_artist_id))?;
            Ok(artist.and_then(|a| a.cover_track_id))
        })
    }

    pub fn sources(&self) -> Arc<SourcesManager> {
        self.sources.clone()
    }
}

/// HashMap utility for API responses.
pub type TrackMap = HashMap<String, Track>;

#[cfg(test)]
mod disk_tests;
