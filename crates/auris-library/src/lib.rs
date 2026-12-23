//! Music library: persistent index (sled), source scanning,
//! album/artist aggregation, simple full-text search, covers.

use std::collections::HashMap;
use std::path::Path;
use std::sync::{Arc, Mutex};

use auris_core::{
    Album, Artist, AurisError, DecadeFacet, GenreFacet, MatchOverrides, MutexExt, Result, Track,
};
use auris_sources::SourcesManager;

mod browse;
mod caches;
mod covers;
mod favorites;
mod groups;
mod history;
mod index;
mod match_overrides;
mod migrate;
mod playlists;
mod scan;
mod search;
mod shares;
mod smart;
pub use scan::{ScanPhase, ScanStatus};
pub use search::SEARCH_CAP;
pub use smart::eval_smart_tracks;

/// What the library writes in the data directory, for a factory reset.
pub const DATA_DIRS: [&str; 4] = [
    migrate::INDEX_DIR,
    migrate::COPY_DIR,
    migrate::OLD_DIR,
    covers::COVERS_DIR,
];

const TREE_TRACKS: &str = "tracks";
const TREE_BY_URI: &str = "by_uri";
/// Pictures stored by an Auris older than #935, see `covers`.
const TREE_COVERS: &str = "covers";
const TREE_ALBUMS: &str = "albums";
const TREE_ALBUM_BY_KEY: &str = "album_by_key";
const TREE_ARTISTS: &str = "artists";
const TREE_ARTIST_BY_KEY: &str = "artist_by_key";

const TREE_PLAYLISTS: &str = "playlists";
const TREE_SHARES: &str = "shares";
const TREE_BIOS: &str = "bios";
const TREE_FAVS: &str = "favs";
const TREE_HISTORY: &str = "history";
const TREE_SKIPS: &str = "skips";
const TREE_PINS: &str = "pins";
/// Integrated loudness (LUFS) measured per track, cached (#37).
const TREE_LUFS: &str = "lufs";

/// Memoization of aggregated lists: avoids re-reading/sorting/decoding the whole index
/// sled on every UI request (16k tracks = several tens of ms, felt as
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
    db: sled::Db,
    covers: Arc<covers::CoverStore>,
    sources: Arc<SourcesManager>,
    scan_status: Arc<Mutex<ScanStatus>>,
    memo: Arc<Mutex<Memos>>,
    /// Owns the `match_overrides` store handed (weakly) to the sources (#832):
    /// dropping the library releases the sled lock on the data dir.
    _match_overrides: Arc<dyn MatchOverrides>,
}

fn enc<T: serde::Serialize>(v: &T) -> Result<Vec<u8>> {
    serde_json::to_vec(v).map_err(|e| AurisError::Storage(e.to_string()))
}
fn dec<T: serde::de::DeserializeOwned>(bytes: &[u8]) -> Result<T> {
    serde_json::from_slice(bytes).map_err(|e| AurisError::Storage(e.to_string()))
}
/// Conversion of sled errors into AurisError.
fn se(e: sled::Error) -> AurisError {
    AurisError::Storage(e.to_string())
}

impl Library {
    /// Opens (or creates) the library in `data_dir/library`.
    pub fn open(data_dir: &Path, sources: Arc<SourcesManager>) -> Result<Self> {
        let db = migrate::open_index(data_dir, migrate::COPY_FREE_BYTES)?;
        for t in [
            TREE_TRACKS,
            TREE_BY_URI,
            TREE_ALBUMS,
            TREE_ALBUM_BY_KEY,
            TREE_ARTISTS,
            TREE_ARTIST_BY_KEY,
            TREE_PLAYLISTS,
            TREE_SHARES,
            TREE_BIOS,
            TREE_FAVS,
            TREE_HISTORY,
            TREE_SKIPS,
            TREE_PINS,
        ] {
            db.open_tree(t)
                .map_err(|e| AurisError::Storage(e.to_string()))?;
        }
        let store: Arc<dyn MatchOverrides> =
            Arc::new(match_overrides::SledMatchOverrides::open(&db)?);
        sources.set_match_overrides(&store);
        let covers = Arc::new(covers::CoverStore::open(data_dir, &db)?);
        migrate::spawn(data_dir, &covers);
        let memo = Arc::new(Mutex::new(Memos::default()));
        groups::spawn(&covers, &memo)?;
        Ok(Library {
            db,
            covers,
            sources,
            scan_status: Arc::new(Mutex::new(ScanStatus::default())),
            memo,
            _match_overrides: store,
        })
    }

    /// Invalidates all memos (index mutation: upsert, scan, purge…).
    pub fn invalidate(&self) {
        *self.memo.lock_or_recover() = Memos::default();
    }

    /// Puts the index on disk: call it before the process ends. Gives up after
    /// 5 s: Docker kills a container that takes 10 s to stop.
    pub fn flush(&self) -> Result<()> {
        let limit = std::time::Duration::from_secs(5);
        let covers = self.covers.clone();
        covers::within(limit, move || {
            migrate::stop_counting(&covers)?;
            covers.flush(limit)
        })
    }

    pub fn sources(&self) -> Arc<SourcesManager> {
        self.sources.clone()
    }

    fn tree(&self, name: &str) -> sled::Tree {
        self.db.open_tree(name).expect("tree sled ouverte a l'init")
    }
}

/// HashMap utility for API responses.
pub type TrackMap = HashMap<String, Track>;
