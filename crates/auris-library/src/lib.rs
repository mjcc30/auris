//! Music library: persistent index (sled), source scanning,
//! album/artist aggregation, simple full-text search, covers.

use std::collections::HashMap;
use std::path::Path;
use std::sync::{Arc, Mutex, MutexGuard};

use auris_core::{
    Album, Artist, AurisError, DecadeFacet, GenreFacet, MatchOverrides, MutexExt, Result, Track,
};
use auris_sources::SourcesManager;

mod app_queue;
mod blobs;
mod bookmarks;
mod browse;
mod caches;
mod changes;
mod covers;
mod depths;
mod disk;
mod favorites;
mod groups;
mod history;
mod index;
mod match_overrides;
mod migrate;
mod playlists;
mod ratings;
mod relink;
mod restore;
mod scan;
mod search;
mod shares;
mod smart;
mod snapshot;
mod user_data;
pub use changes::LibraryChanges;
pub use covers::CoverPart;
pub use restore::{
    Entries, OLD_CONFIG, PENDING_RESTORE, Restored, UserBackup, remove_pending, undo_config,
};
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
/// Play queue saved by the Subsonic apps (#1086).
const TREE_APP_QUEUE: &str = "app_queue";
/// Ratings and bookmarks of the Subsonic apps (#1086).
const TREE_RATINGS: &str = "ratings";
const TREE_BOOKMARKS: &str = "bookmarks";
/// Ids of the records of a backup whose music no scan has found yet, see `relink`.
const TREE_RESTORED: &str = "restored";
/// Ids of the sources whose last scan has not read every file, see `relink`.
const TREE_UNREAD: &str = "unread_sources";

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
    db: disk::Index,
    covers: Arc<covers::CoverStore>,
    sources: Arc<SourcesManager>,
    scan_status: Arc<Mutex<ScanStatus>>,
    memo: Arc<Mutex<Memos>>,
    changes: changes::Changes,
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
    match e {
        sled::Error::Io(e) if e.kind() == std::io::ErrorKind::StorageFull => {
            AurisError::DiskFull(e.to_string())
        }
        e => AurisError::Storage(e.to_string()),
    }
}

impl Library {
    /// Opens (or creates) the library in `data_dir/library`.
    pub fn open(data_dir: &Path, sources: Arc<SourcesManager>) -> Result<Self> {
        let dir = data_dir.join(migrate::INDEX_DIR);
        let free = Box::new(move || disk::available_bytes(&dir));
        Self::open_on(data_dir, sources, free)
    }

    fn open_on(
        data_dir: &Path,
        sources: Arc<SourcesManager>,
        free: disk::FreeBytes,
    ) -> Result<Self> {
        let db = migrate::open_index(data_dir, migrate::COPY_FREE_BYTES)?;
        let db = disk::Index::new(db, &data_dir.join(migrate::INDEX_DIR), free);
        db.keep_reserve();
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
            TREE_LUFS,
            TREE_APP_QUEUE,
            TREE_RATINGS,
            TREE_BOOKMARKS,
            TREE_RESTORED,
        ] {
            db.open_tree(t).map_err(se)?;
        }
        let covers = Arc::new(covers::CoverStore::open(data_dir, &db)?);
        let writing = covers.choices_writing.clone();
        let store: Arc<dyn MatchOverrides> =
            Arc::new(match_overrides::SledMatchOverrides::open(&db, writing)?);
        sources.set_match_overrides(&store);
        migrate::spawn(data_dir, &covers);
        let memo = Arc::new(Mutex::new(Memos::default()));
        groups::spawn(&covers, &memo)?;
        depths::spawn(&covers, &sources, &memo);
        Ok(Library {
            db,
            covers,
            sources,
            scan_status: Arc::new(Mutex::new(ScanStatus::default())),
            memo,
            changes: Default::default(),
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
            // both, even if the first is refused
            migrate::stop_counting(&covers).and(covers.flush(limit))
        })
    }

    /// Track whose picture stands for an album or an artist. Only reads their
    /// entry: a sync asks for hundreds of them.
    pub fn cover_track_id(&self, album_or_artist_id: &str) -> Option<String> {
        let entry = |tree| self.tree(tree).get(album_or_artist_id).ok().flatten();
        if let Some(album) = entry(TREE_ALBUMS) {
            return dec::<Album>(&album).ok()?.cover_track_id;
        }
        dec::<Artist>(&entry(TREE_ARTISTS)?).ok()?.cover_track_id
    }

    /// The lock of what the user keeps, for a change of it (see `CoverStore`).
    fn keeping(&self) -> MutexGuard<'_, ()> {
        disk::waiting(|| self.covers.keeping.lock_or_recover())
    }

    pub fn sources(&self) -> Arc<SourcesManager> {
        self.sources.clone()
    }

    fn tree(&self, name: &str) -> disk::Tree {
        self.db.open_tree(name).expect("tree sled ouverte a l'init")
    }
}

/// HashMap utility for API responses.
pub type TrackMap = HashMap<String, Track>;
