//! Music library: persistent index (sled), source scanning,
//! album/artist aggregation, simple full-text search, covers.

use std::collections::HashMap;
use std::path::Path;
use std::sync::{Arc, Mutex};

use auris_core::{
    Album, Artist, AurisError, DecadeFacet, FavKind, Favorites, GenreFacet, HistoryEntry,
    LibraryStats, PinKind, Pins, Playlist, Result, SearchGroup, SearchResults, ShareKind,
    ShareLink, SkipEntry, SmartField, SmartOp, SmartRule, SmartRules, SmartSort, Source, Track,
};
use auris_player::probe_meta_with_path;
use auris_sources::{SourcesManager, make_uri};
use futures_util::StreamExt;

/// Phase of an ongoing scan (#319).
#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize, serde::Deserialize, Default)]
#[serde(rename_all = "lowercase")]
pub enum ScanPhase {
    #[default]
    Idle,
    /// Walking the source tree, discovering audio files.
    Collect,
    /// Probing files (ffprobe) and indexing them.
    Probe,
    /// Scan finished.
    Done,
}

/// Status of an ongoing scan (exposed to the UI).
#[derive(Debug, Clone, serde::Serialize, serde::Deserialize, Default)]
pub struct ScanStatus {
    pub running: bool,
    pub source_id: Option<String>,
    pub source_name: Option<String>,
    pub scanned: usize,
    pub added: usize,
    pub errors: usize,
    pub last_error: Option<String>,
    pub finished_at: Option<i64>,
    /// Audio files discovered so far (grows during the collect phase) (#319).
    pub total: usize,
    /// Current phase of the scan (#319).
    pub phase: ScanPhase,
    /// URI currently being probed (#319).
    pub current: Option<String>,
}

const TREE_TRACKS: &str = "tracks";
const TREE_BY_URI: &str = "by_uri";
const TREE_COVERS: &str = "covers";
const TREE_ALBUMS: &str = "albums";
const TREE_ALBUM_BY_KEY: &str = "album_by_key";
const TREE_ARTISTS: &str = "artists";
const TREE_ARTIST_BY_KEY: &str = "artist_by_key";

const TREE_PLAYLISTS: &str = "playlists";
const TREE_SHARES: &str = "shares";
const TREE_BIOS: &str = "bios";
const TREE_FAVS: &str = "favs";
const FAVS_KEY: &str = "all";
const TREE_HISTORY: &str = "history";
const HISTORY_KEY: &str = "all";
const TREE_SKIPS: &str = "skips";
const SKIPS_KEY: &str = "all";
/// Recorded skips: max number of entries kept (#120).
const SKIPS_CAP: usize = 500;
/// Playback history: max number of entries kept (#69).
const HISTORY_CAP: usize = 500;
const TREE_PINS: &str = "pins";
const PINS_KEY: &str = "all";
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

const TTL_TRACKS: std::time::Duration = std::time::Duration::from_secs(10);
const TTL_ALBUMS: std::time::Duration = std::time::Duration::from_secs(30);
const TTL_ARTISTS: std::time::Duration = std::time::Duration::from_secs(30);
const TTL_FACETS: std::time::Duration = std::time::Duration::from_secs(60);

pub struct Library {
    db: sled::Db,
    sources: Arc<SourcesManager>,
    scan_status: Arc<Mutex<ScanStatus>>,
    memo: Arc<Mutex<Memos>>,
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
        let path = data_dir.join("library");
        let db = sled::open(path).map_err(|e| AurisError::Storage(e.to_string()))?;
        for t in [
            TREE_TRACKS,
            TREE_BY_URI,
            TREE_COVERS,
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
        Ok(Library {
            db,
            sources,
            scan_status: Arc::new(Mutex::new(ScanStatus::default())),
            memo: Arc::new(Mutex::new(Memos::default())),
        })
    }

    /// Invalidates all memos (index mutation: upsert, scan, purge…).
    pub fn invalidate(&self) {
        *self.memo.lock().unwrap() = Memos::default();
    }

    pub fn sources(&self) -> Arc<SourcesManager> {
        self.sources.clone()
    }

    fn tree(&self, name: &str) -> sled::Tree {
        self.db.open_tree(name).expect("tree sled ouverte a l'init")
    }

    pub fn scan_status(&self) -> ScanStatus {
        self.scan_status.lock().unwrap().clone()
    }

    /// Launches a background scan for one source. Returns immediately.
    pub fn scan_source(&self, source_id: &str) -> Result<()> {
        {
            let mut st = self.scan_status.lock().unwrap();
            if st.running {
                return Err(AurisError::Other("un scan est deja en cours".into()));
            }
            st.running = true;
            st.source_id = Some(source_id.to_string());
            st.source_name = self.sources.get(source_id).map(|s| s.name);
            st.scanned = 0;
            st.added = 0;
            st.errors = 0;
            st.last_error = None;
            st.finished_at = None;
            st.total = 0;
            st.phase = ScanPhase::Collect;
            st.current = None;
        }
        let db = self.db.clone();
        let sources = self.sources.clone();
        let status = self.scan_status.clone();
        let sid = source_id.to_string();
        let memo = self.memo.clone();
        *memo.lock().unwrap() = Memos::default();
        std::thread::spawn(move || {
            let rt = match tokio::runtime::Builder::new_current_thread()
                .enable_all()
                .build()
            {
                Ok(r) => r,
                Err(e) => {
                    status.lock().unwrap().last_error = Some(e.to_string());
                    status.lock().unwrap().running = false;
                    status.lock().unwrap().finished_at = Some(chrono::Utc::now().timestamp());
                    *memo.lock().unwrap() = Memos::default();
                    return;
                }
            };
            rt.block_on(scan_source_blocking(db, sources, status, sid));
            *memo.lock().unwrap() = Memos::default();
        });
        Ok(())
    }

    /// Launches a scan of all active sources, chained one by one.
    pub fn scan_all(&self) -> Result<()> {
        {
            let mut st = self.scan_status.lock().unwrap();
            if st.running {
                return Err(AurisError::Other("un scan est deja en cours".into()));
            }
            st.running = true;
            st.source_id = None;
            st.source_name = Some("Toutes les sources".into());
            st.scanned = 0;
            st.added = 0;
            st.errors = 0;
            st.last_error = None;
            st.finished_at = None;
            st.total = 0;
            st.phase = ScanPhase::Collect;
            st.current = None;
        }
        let sources: Vec<Source> = self
            .sources
            .list()
            .into_iter()
            // #463 : streaming kinds and the live input have no files to index
            .filter(|s| s.enabled && s.kind.is_scannable())
            .collect();
        let db = self.db.clone();
        let mgr = self.sources.clone();
        let status = self.scan_status.clone();
        let memo = self.memo.clone();
        *memo.lock().unwrap() = Memos::default();
        std::thread::spawn(move || {
            let rt = match tokio::runtime::Builder::new_current_thread()
                .enable_all()
                .build()
            {
                Ok(r) => r,
                Err(e) => {
                    let mut st = status.lock().unwrap();
                    st.last_error = Some(e.to_string());
                    st.running = false;
                    st.finished_at = Some(chrono::Utc::now().timestamp());
                    *memo.lock().unwrap() = Memos::default();
                    return;
                }
            };
            for s in sources {
                {
                    let mut st = status.lock().unwrap();
                    st.running = true;
                    st.source_id = Some(s.id.clone());
                    st.source_name = Some(s.name.clone());
                }
                rt.block_on(scan_source_blocking(
                    db.clone(),
                    mgr.clone(),
                    status.clone(),
                    s.id.clone(),
                ));
            }
            let mut st = status.lock().unwrap();
            st.running = false;
            st.finished_at = Some(chrono::Utc::now().timestamp());
            *memo.lock().unwrap() = Memos::default();
        });
        Ok(())
    }

    pub fn track(&self, id: &str) -> Option<Track> {
        let t = self.tree(TREE_TRACKS);
        t.get(id.as_bytes())
            .ok()?
            .and_then(|v| dec::<Track>(&v).ok())
    }

    // ---------- reads ----------

    pub fn track_count(&self) -> usize {
        self.tree(TREE_TRACKS).len()
    }

    pub fn tracks(&self) -> Vec<Track> {
        {
            let m = self.memo.lock().unwrap();
            if let Some((at, v)) = &m.tracks
                && at.elapsed() < TTL_TRACKS
            {
                return v.as_ref().clone();
            }
        }
        let tree = self.tree(TREE_TRACKS);
        let mut out = Vec::new();
        for (_, v) in tree.iter().flatten() {
            if let Ok(t) = dec::<Track>(&v) {
                out.push(t);
            }
        }
        out.sort_by(|a, b| {
            a.album_key
                .cmp(&b.album_key)
                .then(a.disc_number.unwrap_or(0).cmp(&b.disc_number.unwrap_or(0)))
                .then(
                    a.track_number
                        .unwrap_or(0)
                        .cmp(&b.track_number.unwrap_or(0)),
                )
        });
        let arc = Arc::new(out);
        self.memo.lock().unwrap().tracks = Some((std::time::Instant::now(), arc.clone()));
        arc.as_ref().clone()
    }

    /// Track page (genre/decade filters + q substring on title/artist/album),
    /// with the total before pagination — for a fast "Tracks" tab even with
    /// tens of thousands of tracks (#89).
    pub fn tracks_page(
        &self,
        genre: Option<&str>,
        decade: Option<u32>,
        q: Option<&str>,
        limit: usize,
        offset: usize,
    ) -> (usize, Vec<Track>) {
        let all = self.tracks_filtered(genre, decade);
        let ql = q.map(|s| s.trim().to_lowercase()).filter(|s| !s.is_empty());
        let filtered: Vec<Track> = match &ql {
            Some(ql) => all
                .into_iter()
                .filter(|t| {
                    t.title.to_lowercase().contains(ql)
                        || t.artist.to_lowercase().contains(ql)
                        || t.album_artist.to_lowercase().contains(ql)
                        || t.album.to_lowercase().contains(ql)
                })
                .collect(),
            None => all,
        };
        let total = filtered.len();
        let items = filtered.into_iter().skip(offset).take(limit).collect();
        (total, items)
    }

    pub fn get_by_uri(&self, uri: &str) -> Option<Track> {
        let tree = self.tree(TREE_BY_URI);
        let id = tree.get(uri.as_bytes()).ok()??;
        let id: String = dec(&id).ok()?;
        let t = self.tree(TREE_TRACKS);
        t.get(id.as_bytes())
            .ok()?
            .and_then(|v| dec::<Track>(&v).ok())
    }

    /// Inserts or replaces a track in the index (idempotent by id and by URI).
    /// Used for tracks played outside a scan (folder browsed directly).
    pub fn upsert_track(&self, t: &Track) -> Result<()> {
        self.tree(TREE_TRACKS)
            .insert(t.id.as_bytes(), enc(t)?)
            .map_err(se)?;
        self.tree(TREE_BY_URI)
            .insert(t.uri.as_bytes(), enc(&t.id)?)
            .map_err(se)?;
        self.invalidate();
        Ok(())
    }

    pub fn search(&self, q: &str) -> Vec<Track> {
        let q = q.to_lowercase();
        self.tracks()
            .into_iter()
            .filter(|t| {
                t.title.to_lowercase().contains(&q)
                    || t.artist.to_lowercase().contains(&q)
                    || t.album.to_lowercase().contains(&q)
                    || t.genre
                        .as_deref()
                        .map(|g| g.to_lowercase().contains(&q))
                        .unwrap_or(false)
            })
            .collect()
    }

    /// Search grouped by type, Nova-style (#71): tracks, albums, artists, playlists.
    /// `source_id` restricts the search to one source (albums/artists/playlists filtered
    /// accordingly). Each group is capped at `SEARCH_CAP` items, `total` keeps the
    /// true count. Embedded semantic ranking (#38): field-weighted BM25-lite,
    /// synonym/mood expansion, fuzzy matching by trigrams.
    pub fn search_grouped(&self, q: &str, source_id: Option<&str>) -> SearchResults {
        let src = source_id.map(str::trim).filter(|s| !s.is_empty());
        let terms = auris_core::search_semantic::query_terms(q);
        let all = self.tracks();
        let mut scored: Vec<(f64, Track)> = all
            .iter()
            .filter(|t| src.map(|s| t.source_id == s).unwrap_or(true))
            .map(|t| {
                let fields = auris_core::search_semantic::track_fields(
                    &t.title,
                    &t.artist,
                    &t.album_artist,
                    &t.album,
                    t.genre.as_deref(),
                );
                (
                    auris_core::search_semantic::score_fields(&terms, &fields),
                    t.clone(),
                )
            })
            .filter(|(s, _)| *s > 0.0 || terms.is_empty()) // empty q = everything, as before #38
            .collect();
        scored.sort_by(|a, b| {
            b.0.partial_cmp(&a.0)
                .unwrap_or(std::cmp::Ordering::Equal)
                .then_with(|| a.1.title.to_lowercase().cmp(&b.1.title.to_lowercase()))
        });
        let tracks: Vec<Track> = scored.into_iter().map(|(_, t)| t).collect();

        // Keys of the albums/artists present in the filtered source (all tracks).
        let src_album_keys: std::collections::HashSet<&str> = all
            .iter()
            .filter(|t| src.map(|s| t.source_id == s).unwrap_or(true))
            .map(|t| t.album_key.as_str())
            .collect();
        let src_artist_keys: std::collections::HashSet<&str> = all
            .iter()
            .filter(|t| src.map(|s| t.source_id == s).unwrap_or(true))
            .map(|t| t.artist_key.as_str())
            .collect();
        let mut albums: Vec<(f64, Album)> = self
            .albums()
            .into_iter()
            .filter(|a| src.is_none() || src_album_keys.contains(album_key_of(a).as_str()))
            .map(|a| {
                let s = auris_core::search_semantic::score_fields(
                    &terms,
                    &[(&a.title, 3.0), (&a.artist, 2.0)],
                );
                (s, a)
            })
            .filter(|(s, _)| *s > 0.0 || terms.is_empty()) // empty q = everything, as before #38
            .collect();
        albums.sort_by(|a, b| {
            b.0.partial_cmp(&a.0)
                .unwrap_or(std::cmp::Ordering::Equal)
                .then_with(|| a.1.title.to_lowercase().cmp(&b.1.title.to_lowercase()))
        });
        let albums: Vec<Album> = albums.into_iter().map(|(_, a)| a).collect();
        let mut artists: Vec<(f64, Artist)> = self
            .artists()
            .into_iter()
            .filter(|a| src.is_none() || src_artist_keys.contains(a.name.to_lowercase().as_str()))
            .map(|a| {
                let s = auris_core::search_semantic::score_fields(&terms, &[(&a.name, 3.0)]);
                (s, a)
            })
            .filter(|(s, _)| *s > 0.0 || terms.is_empty()) // empty q = everything, as before #38
            .collect();
        artists.sort_by(|a, b| {
            b.0.partial_cmp(&a.0)
                .unwrap_or(std::cmp::Ordering::Equal)
                .then_with(|| a.1.name.to_lowercase().cmp(&b.1.name.to_lowercase()))
        });
        let artists: Vec<Artist> = artists.into_iter().map(|(_, a)| a).collect();
        let track_src: HashMap<&str, &str> = all
            .iter()
            .map(|t| (t.id.as_str(), t.source_id.as_str()))
            .collect();
        let mut playlists: Vec<(f64, Playlist)> = self
            .playlists()
            .into_iter()
            .filter(|p| match src {
                None => true,
                Some(s) => p
                    .track_ids
                    .iter()
                    .any(|id| track_src.get(id.as_str()) == Some(&s)),
            })
            .map(|p| {
                let s = auris_core::search_semantic::score_fields(&terms, &[(&p.name, 3.0)]);
                (s, p)
            })
            .filter(|(s, _)| *s > 0.0 || terms.is_empty()) // empty q = everything, as before #38
            .collect();
        playlists.sort_by(|a, b| {
            b.0.partial_cmp(&a.0)
                .unwrap_or(std::cmp::Ordering::Equal)
                .then_with(|| a.1.name.to_lowercase().cmp(&b.1.name.to_lowercase()))
        });
        let playlists: Vec<Playlist> = playlists.into_iter().map(|(_, p)| p).collect();

        SearchResults {
            tracks: cap_group(tracks),
            albums: cap_group(albums),
            artists: cap_group(artists),
            playlists: cap_group(playlists),
            radios: SearchGroup {
                total: 0,
                items: Vec::new(),
            },
            sources: SearchGroup {
                total: 0,
                items: Vec::new(),
            },
        }
    }

    pub fn albums(&self) -> Vec<Album> {
        {
            let m = self.memo.lock().unwrap();
            if let Some((at, v)) = &m.albums
                && at.elapsed() < TTL_ALBUMS
            {
                return v.as_ref().clone();
            }
        }
        let tree = self.tree(TREE_ALBUMS);
        let mut out: Vec<Album> = tree
            .iter()
            .filter_map(|r| r.ok())
            .filter_map(|(_, v)| dec::<Album>(&v).ok())
            .collect();
        out.sort_by(|a, b| {
            a.artist
                .to_lowercase()
                .cmp(&b.artist.to_lowercase())
                .then(a.title.cmp(&b.title))
        });
        let arc = Arc::new(out);
        self.memo.lock().unwrap().albums = Some((std::time::Instant::now(), arc.clone()));
        arc.as_ref().clone()
    }

    pub fn album(&self, album_id: &str) -> Option<(Album, Vec<Track>)> {
        let albums = self.tree(TREE_ALBUMS);
        let album: Album = dec(&albums.get(album_id.as_bytes()).ok()??).ok()?;
        let tracks = self
            .tracks()
            .into_iter()
            .filter(|t| t.album_key == album_key_of(&album))
            .collect();
        Some((album, tracks))
    }

    pub fn artists(&self) -> Vec<Artist> {
        {
            let m = self.memo.lock().unwrap();
            if let Some((at, v)) = &m.artists
                && at.elapsed() < TTL_ARTISTS
            {
                return v.as_ref().clone();
            }
        }
        let tree = self.tree(TREE_ARTISTS);
        let mut out: Vec<Artist> = tree
            .iter()
            .filter_map(|r| r.ok())
            .filter_map(|(_, v)| dec::<Artist>(&v).ok())
            .collect();
        out.sort_by_key(|a| a.name.to_lowercase());
        let arc = Arc::new(out);
        self.memo.lock().unwrap().artists = Some((std::time::Instant::now(), arc.clone()));
        arc.as_ref().clone()
    }

    /// Global stats computed from the tracks (deduplicated keys) — #74.
    pub fn stats(&self) -> LibraryStats {
        let tracks = self.tracks();
        let artists = tracks
            .iter()
            .map(|t| t.artist_key.to_lowercase())
            .collect::<std::collections::HashSet<_>>()
            .len();
        let albums = tracks
            .iter()
            .map(|t| t.album_key.to_lowercase())
            .collect::<std::collections::HashSet<_>>()
            .len();
        LibraryStats {
            artists,
            albums,
            tracks: tracks.len(),
            playtime_secs: tracks.iter().map(|t| t.duration_secs.unwrap_or(0.0)).sum(),
        }
    }

    pub fn artist(&self, artist_id: &str) -> Option<(Artist, Vec<Album>)> {
        let artists = self.tree(TREE_ARTISTS);
        let artist: Artist = dec(&artists.get(artist_id.as_bytes()).ok()??).ok()?;
        let albums = self
            .albums()
            .into_iter()
            .filter(|a| a.artist.to_lowercase() == artist.name.to_lowercase())
            .collect();
        Some((artist, albums))
    }

    /// All tracks of an artist, sorted by album/disc/track.
    pub fn artist_tracks(&self, artist_id: &str) -> Option<Vec<Track>> {
        let (artist, _) = self.artist(artist_id)?;
        let mut tracks: Vec<Track> = self
            .tracks()
            .into_iter()
            .filter(|t| t.artist.to_lowercase() == artist.name.to_lowercase())
            .collect();
        tracks.sort_by(|a, b| {
            (
                a.album.to_lowercase(),
                a.disc_number.unwrap_or(1),
                a.track_number.unwrap_or(0),
                a.title.to_lowercase(),
            )
                .cmp(&(
                    b.album.to_lowercase(),
                    b.disc_number.unwrap_or(1),
                    b.track_number.unwrap_or(0),
                    b.title.to_lowercase(),
                ))
        });
        Some(tracks)
    }

    /// "Genre" facets aggregated from track tags (sorted by track count).
    pub fn genres(&self) -> Vec<GenreFacet> {
        {
            let m = self.memo.lock().unwrap();
            if let Some((at, v)) = &m.genres
                && at.elapsed() < TTL_FACETS
            {
                return v.as_ref().clone();
            }
        }
        let out = self.genres_uncached();
        let arc = Arc::new(out);
        self.memo.lock().unwrap().genres = Some((std::time::Instant::now(), arc.clone()));
        arc.as_ref().clone()
    }

    fn genres_uncached(&self) -> Vec<GenreFacet> {
        let mut by_key: HashMap<String, GenreFacet> = HashMap::new();
        let mut album_keys: HashMap<String, std::collections::HashSet<String>> = HashMap::new();
        for t in self.tracks() {
            for g in genre_tags(&t) {
                let key = g.to_lowercase();
                let e = by_key.entry(key.clone()).or_insert_with(|| GenreFacet {
                    name: g,
                    track_count: 0,
                    album_count: 0,
                    cover_track_id: None,
                });
                e.track_count += 1;
                album_keys
                    .entry(key)
                    .or_default()
                    .insert(t.album_key.clone());
                if e.cover_track_id.is_none() && t.has_cover {
                    e.cover_track_id = Some(t.id.clone());
                }
            }
        }
        let mut out: Vec<GenreFacet> = by_key
            .into_iter()
            .map(|(k, mut f)| {
                f.album_count = album_keys.remove(&k).map(|s| s.len()).unwrap_or(0);
                f
            })
            .collect();
        out.sort_by(|a, b| {
            b.track_count
                .cmp(&a.track_count)
                .then(a.name.to_lowercase().cmp(&b.name.to_lowercase()))
        });
        out
    }

    /// "Decade" facets aggregated from the track year (sorted from most recent to oldest).
    pub fn decades(&self) -> Vec<DecadeFacet> {
        {
            let m = self.memo.lock().unwrap();
            if let Some((at, v)) = &m.decades
                && at.elapsed() < TTL_FACETS
            {
                return v.as_ref().clone();
            }
        }
        let out = self.decades_uncached();
        let arc = Arc::new(out);
        self.memo.lock().unwrap().decades = Some((std::time::Instant::now(), arc.clone()));
        arc.as_ref().clone()
    }

    fn decades_uncached(&self) -> Vec<DecadeFacet> {
        let mut by_decade: HashMap<u32, DecadeFacet> = HashMap::new();
        let mut album_keys: HashMap<u32, std::collections::HashSet<String>> = HashMap::new();
        for t in self.tracks() {
            let Some(year) = t.year else { continue };
            let decade = year / 10 * 10;
            let e = by_decade.entry(decade).or_insert_with(|| DecadeFacet {
                decade,
                track_count: 0,
                album_count: 0,
                cover_track_id: None,
            });
            e.track_count += 1;
            album_keys
                .entry(decade)
                .or_default()
                .insert(t.album_key.clone());
            if e.cover_track_id.is_none() && t.has_cover {
                e.cover_track_id = Some(t.id.clone());
            }
        }
        let mut out: Vec<DecadeFacet> = by_decade
            .into_iter()
            .map(|(d, mut f)| {
                f.album_count = album_keys.remove(&d).map(|s| s.len()).unwrap_or(0);
                f
            })
            .collect();
        out.sort_by_key(|a| std::cmp::Reverse(a.decade));
        out
    }

    /// Tracks filtered by genre (case-insensitive) and/or decade (e.g. 1990).
    pub fn tracks_filtered(&self, genre: Option<&str>, decade: Option<u32>) -> Vec<Track> {
        self.tracks()
            .into_iter()
            .filter(|t| {
                genre
                    .map(|g| genre_tags(t).iter().any(|x| x.eq_ignore_ascii_case(g)))
                    .unwrap_or(true)
                    && decade
                        .map(|d| t.year.map(|y| y / 10 * 10 == d).unwrap_or(false))
                        .unwrap_or(true)
            })
            .collect()
    }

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

    // ---------- playlists ----------

    pub fn playlists(&self) -> Vec<Playlist> {
        let tree = self.tree(TREE_PLAYLISTS);
        let mut out: Vec<Playlist> = tree
            .iter()
            .filter_map(|r| r.ok())
            .filter_map(|(_, v)| dec::<Playlist>(&v).ok())
            .collect();
        out.sort_by_key(|a| std::cmp::Reverse(a.created_at));
        out
    }

    /// Creates a playlist. Unknown IDs are filtered out on read.
    pub fn create_playlist(&self, name: &str, track_ids: Vec<String>) -> Result<Playlist> {
        let name = name.trim();
        if name.is_empty() {
            return Err(AurisError::other("nom de playlist vide"));
        }
        let p = Playlist {
            id: uuid::Uuid::new_v4().to_string(),
            name: name.to_string(),
            track_ids,
            created_at: chrono::Utc::now().timestamp(),
            rules: None,
        };
        self.tree(TREE_PLAYLISTS)
            .insert(p.id.as_bytes(), enc(&p)?)
            .map_err(se)?;
        Ok(p)
    }

    /// Adds tracks to an existing playlist (duplicate IDs are
    /// ignored). Returns the updated playlist, or None if not found.
    pub fn add_to_playlist(&self, id: &str, track_ids: Vec<String>) -> Result<Option<Playlist>> {
        let raw = self.tree(TREE_PLAYLISTS).get(id.as_bytes()).ok().flatten();
        let mut p: Playlist = match raw.and_then(|v| dec::<Playlist>(&v).ok()) {
            Some(p) => p,
            None => return Ok(None),
        };
        for tid in track_ids {
            if !p.track_ids.contains(&tid) {
                p.track_ids.push(tid);
            }
        }
        self.tree(TREE_PLAYLISTS)
            .insert(p.id.as_bytes(), enc(&p)?)
            .map_err(se)?;
        Ok(Some(p))
    }

    /// Playlist + its resolved tracks. For a smart playlist (#98), the tracks
    /// are evaluated dynamically from the rules; otherwise static IDs.
    pub fn playlist(&self, id: &str) -> Option<(Playlist, Vec<Track>)> {
        let p: Playlist = dec(&self.tree(TREE_PLAYLISTS).get(id.as_bytes()).ok()??).ok()?;
        let tracks = match &p.rules {
            Some(r) => self.eval_smart(r),
            None => p
                .track_ids
                .iter()
                .filter_map(|tid| self.track(tid))
                .collect(),
        };
        Some((p, tracks))
    }

    pub fn delete_playlist(&self, id: &str) -> Result<bool> {
        Ok(self
            .tree(TREE_PLAYLISTS)
            .remove(id.as_bytes())
            .map_err(se)?
            .is_some())
    }

    /// Creates a smart playlist (#98): dynamic list evaluated on each read.
    pub fn create_smart_playlist(&self, name: &str, rules: SmartRules) -> Result<Playlist> {
        let mut p = self.create_playlist(name, Vec::new())?;
        p.rules = Some(rules);
        self.tree(TREE_PLAYLISTS)
            .insert(p.id.as_bytes(), enc(&p)?)
            .map_err(se)?;
        Ok(p)
    }

    /// Updates the name and/or rules of a playlist. `rules`: `Some(Some(r))`
    /// = smart playlist, `Some(None)` = back to static, `None` = unchanged.
    pub fn update_playlist(
        &self,
        id: &str,
        name: Option<&str>,
        rules: Option<Option<SmartRules>>,
        // Reordering (#106): replaces `track_ids` (same tracks, new
        // order). Ignored for a smart playlist (the order comes from the rules).
        track_ids: Option<Vec<String>>,
    ) -> Result<Option<Playlist>> {
        let raw = self.tree(TREE_PLAYLISTS).get(id.as_bytes()).ok().flatten();
        let mut p: Playlist = match raw.and_then(|v| dec(&v).ok()) {
            Some(p) => p,
            None => return Ok(None),
        };
        if let Some(n) = name {
            let n = n.trim();
            if n.is_empty() {
                return Err(AurisError::other("nom de playlist vide"));
            }
            p.name = n.to_string();
        }
        if let Some(r) = rules {
            p.rules = r;
        }
        if let Some(ids) = track_ids
            && p.rules.is_none()
        {
            p.track_ids = ids;
        }
        self.tree(TREE_PLAYLISTS)
            .insert(p.id.as_bytes(), enc(&p)?)
            .map_err(se)?;
        Ok(Some(p))
    }

    /// Evaluates smart playlist rules (#98) against the library:
    /// filter (AND/OR), sort, limit.
    pub fn eval_smart(&self, rules: &SmartRules) -> Vec<Track> {
        eval_smart_tracks(self.tracks(), rules)
    }

    // ---------- favorites ----------

    /// Current favorites (list of IDs, insertion order).
    pub fn favorites(&self) -> Favorites {
        self.tree(TREE_FAVS)
            .get(FAVS_KEY)
            .ok()
            .flatten()
            .and_then(|b| dec::<Favorites>(&b).ok())
            .unwrap_or_default()
    }

    fn save_favorites(&self, f: &Favorites) -> Result<()> {
        self.tree(TREE_FAVS).insert(FAVS_KEY, enc(f)?).map_err(se)?;
        Ok(())
    }

    /// Toggles a favorite. Returns `true` if the resource is now a favorite.
    pub fn toggle_favorite(&self, kind: FavKind, id: &str) -> Result<bool> {
        let id = id.trim();
        if id.is_empty() {
            return Err(AurisError::other("id de favori vide"));
        }
        let mut f = self.favorites();
        let list = match kind {
            FavKind::Track => &mut f.tracks,
            FavKind::Album => &mut f.albums,
            FavKind::Artist => &mut f.artists,
        };
        let now = match list.iter().position(|x| x == id) {
            Some(pos) => {
                list.remove(pos);
                false
            }
            None => {
                list.push(id.to_string());
                true
            }
        };
        self.save_favorites(&f)?;
        Ok(now)
    }

    /// Resolved favorite tracks (unknown IDs are ignored).
    pub fn favorite_tracks(&self) -> Vec<Track> {
        self.favorites()
            .tracks
            .iter()
            .filter_map(|id| self.track(id))
            .collect()
    }

    /// Resolved favorite albums.
    pub fn favorite_albums(&self) -> Vec<Album> {
        self.favorites()
            .albums
            .iter()
            .filter_map(|id| self.album(id).map(|(a, _)| a))
            .collect()
    }

    /// Resolved favorite artists.
    pub fn favorite_artists(&self) -> Vec<Artist> {
        self.favorites()
            .artists
            .iter()
            .filter_map(|id| self.artist(id).map(|(a, _)| a))
            .collect()
    }

    // ---------- playback history (#69) ----------

    fn history_entries(&self) -> Vec<HistoryEntry> {
        self.tree(TREE_HISTORY)
            .get(HISTORY_KEY)
            .ok()
            .flatten()
            .and_then(|b| dec::<Vec<HistoryEntry>>(&b).ok())
            .unwrap_or_default()
    }

    /// Records the start of a play (consecutive dedup, capped at HISTORY_CAP).
    pub fn record_play(&self, track_id: &str) -> Result<()> {
        let mut h = self.history_entries();
        if h.last().map(|e| e.track_id.as_str()) == Some(track_id) {
            return Ok(()); // same track chained (clock tick): don't duplicate
        }
        h.push(HistoryEntry {
            track_id: track_id.to_string(),
            played_at: chrono::Utc::now().timestamp(),
        });
        if h.len() > HISTORY_CAP {
            h.drain(..h.len() - HISTORY_CAP);
        }
        self.tree(TREE_HISTORY)
            .insert(HISTORY_KEY, enc(&h)?)
            .map_err(se)?;
        Ok(())
    }

    /// Recent entries (most recent first), limited to `limit`.
    pub fn history(&self, limit: usize) -> Vec<HistoryEntry> {
        let mut h = self.history_entries();
        h.reverse();
        h.truncate(limit.max(1));
        h
    }

    /// History resolved into full tracks (unknown IDs are ignored).
    pub fn history_tracks(&self, limit: usize) -> Vec<(Track, i64)> {
        self.history(limit)
            .into_iter()
            .filter_map(|e| self.track(&e.track_id).map(|t| (t, e.played_at)))
            .collect()
    }

    // ---------- skips (#120 — Flow) ----------

    fn skip_entries(&self) -> Vec<SkipEntry> {
        self.tree(TREE_SKIPS)
            .get(SKIPS_KEY)
            .ok()
            .flatten()
            .and_then(|b| dec::<Vec<SkipEntry>>(&b).ok())
            .unwrap_or_default()
    }

    /// Records a manual skip on a track (Flow #120), capped at SKIPS_CAP.
    pub fn record_skip(&self, track_id: &str) -> Result<()> {
        let mut sk = self.skip_entries();
        sk.push(SkipEntry {
            track_id: track_id.to_string(),
            skipped_at: chrono::Utc::now().timestamp(),
        });
        if sk.len() > SKIPS_CAP {
            sk.drain(..sk.len() - SKIPS_CAP);
        }
        self.tree(TREE_SKIPS)
            .insert(SKIPS_KEY, enc(&sk)?)
            .map_err(se)?;
        Ok(())
    }

    /// Recent skips (most recent first), limited to `limit`.
    pub fn skips(&self, limit: usize) -> Vec<SkipEntry> {
        let mut sk = self.skip_entries();
        sk.reverse();
        sk.truncate(limit.max(1));
        sk
    }

    /// Skip counts per track (track_id -> number of skips).
    pub fn skip_counts(&self) -> std::collections::BTreeMap<String, u32> {
        let mut m = std::collections::BTreeMap::new();
        for e in self.skip_entries() {
            *m.entry(e.track_id).or_insert(0) += 1;
        }
        m
    }

    // ---------- pins (#70) ----------

    /// Current pins (lists of IDs, insertion order).
    pub fn pins(&self) -> Pins {
        self.tree(TREE_PINS)
            .get(PINS_KEY)
            .ok()
            .flatten()
            .and_then(|b| dec::<Pins>(&b).ok())
            .unwrap_or_default()
    }

    fn save_pins(&self, p: &Pins) -> Result<()> {
        self.tree(TREE_PINS).insert(PINS_KEY, enc(p)?).map_err(se)?;
        Ok(())
    }

    /// Toggles a pin. Returns `true` if the resource is now pinned.
    pub fn toggle_pin(&self, kind: PinKind, id: &str) -> Result<bool> {
        let id = id.trim();
        if id.is_empty() {
            return Err(AurisError::other("id vide".to_string()));
        }
        let mut p = self.pins();
        let list = match kind {
            PinKind::Album => &mut p.albums,
            PinKind::Playlist => &mut p.playlists,
            PinKind::Radio => &mut p.radios,
        };
        let on = match list.iter().position(|x| x == id) {
            Some(i) => {
                list.remove(i);
                false
            }
            None => {
                list.push(id.to_string());
                true
            }
        };
        self.save_pins(&p)?;
        Ok(on)
    }

    /// Resolved pinned albums (pin order, unknown IDs ignored).
    pub fn pinned_albums(&self) -> Vec<Album> {
        self.pins()
            .albums
            .iter()
            .filter_map(|id| self.album(id).map(|(a, _)| a))
            .collect()
    }

    /// Resolved pinned playlists (pin order).
    pub fn pinned_playlists(&self) -> Vec<Playlist> {
        self.pins()
            .playlists
            .iter()
            .filter_map(|id| self.playlist(id).map(|(p, _)| p))
            .collect()
    }

    // ---------- share links ----------

    /// Creates a share link. `expires_in_secs`: `None` = permanent.
    pub fn create_share(
        &self,
        kind: ShareKind,
        id: &str,
        title: &str,
        expires_in_secs: Option<i64>,
    ) -> Result<ShareLink> {
        let now = chrono::Utc::now().timestamp();
        let share = ShareLink {
            token: uuid::Uuid::new_v4().simple().to_string(),
            kind,
            id: id.to_string(),
            title: title.to_string(),
            created_at: now,
            expires_at: expires_in_secs.map(|d| now + d),
        };
        self.tree(TREE_SHARES)
            .insert(share.token.as_bytes(), enc(&share)?)
            .map_err(se)?;
        Ok(share)
    }

    /// All share links, most recent first.
    pub fn shares(&self) -> Vec<ShareLink> {
        let mut out: Vec<ShareLink> = self
            .tree(TREE_SHARES)
            .iter()
            .filter_map(|r| r.ok())
            .filter_map(|(_, v)| dec::<ShareLink>(&v).ok())
            .collect();
        out.sort_by_key(|s| std::cmp::Reverse(s.created_at));
        out
    }

    /// Valid share link (not expired); expired links are purged.
    pub fn share(&self, token: &str) -> Option<ShareLink> {
        let tree = self.tree(TREE_SHARES);
        let raw = tree.get(token.as_bytes()).ok()??;
        let share: ShareLink = dec(&raw).ok()?;
        if share.is_expired(chrono::Utc::now().timestamp()) {
            let _ = tree.remove(token.as_bytes());
            return None;
        }
        Some(share)
    }

    /// Revokes a share link. Returns true if it existed.
    pub fn delete_share(&self, token: &str) -> Result<bool> {
        Ok(self
            .tree(TREE_SHARES)
            .remove(token.as_bytes())
            .map_err(se)?
            .is_some())
    }
}

fn album_key_of(a: &Album) -> String {
    // Same normalization as Track::finalize_keys (#559, multi-disc albums).
    Track::album_key_for(&a.artist, &a.title)
}

/// Fills album credits (label/publisher/copyright) from a track (#73):
/// the first value found wins.
fn merge_album_credits(a: &mut Album, t: &Track) {
    if a.label.is_none() {
        a.label = t.label.clone();
    }
    if a.publisher.is_none() {
        a.publisher = t.publisher.clone();
    }
    if a.copyright.is_none() {
        a.copyright = t.copyright.clone();
    }
}

/// Capping of search result groups (#71).
/// Cap of items per search result group (exposed to the web).
pub const SEARCH_CAP: usize = 30;

fn cap_group<T>(v: Vec<T>) -> SearchGroup<T> {
    SearchGroup {
        total: v.len(),
        items: v.into_iter().take(SEARCH_CAP).collect(),
    }
}

/// Splits a genre tag into facets (separator `;`), trimmed and non-empty.
fn genre_tags(t: &Track) -> Vec<String> {
    t.genre
        .as_deref()
        .map(|g| {
            g.split(';')
                .map(|s| s.trim())
                .filter(|s| !s.is_empty())
                .map(|s| s.to_string())
                .collect()
        })
        .unwrap_or_default()
}

// ---------- Smart playlists (#98) ----------

/// Track field seen as a string (case-insensitive comparisons).
fn smart_field_str(t: &Track, f: SmartField) -> Option<String> {
    match f {
        SmartField::Title => Some(t.title.clone()),
        SmartField::Artist => Some(t.artist.clone()),
        SmartField::Album => Some(t.album.clone()),
        SmartField::AlbumArtist => Some(t.album_artist.clone()),
        SmartField::Genre => t.genre.clone(),
        SmartField::Format => t.format.map(|fmt| match fmt {
            auris_core::AudioFormat::Pcm { .. } => "pcm".to_string(),
            auris_core::AudioFormat::Dsd { .. } => "dsd".to_string(),
        }),
        SmartField::Source => Some(t.source_id.clone()),
        _ => None,
    }
}

/// Track field seen as a number (numeric comparisons).
fn smart_field_num(t: &Track, f: SmartField) -> Option<f64> {
    match f {
        SmartField::Year => t.year.map(f64::from),
        SmartField::DurationSecs => t.duration_secs,
        SmartField::TrackNumber => t.track_number.map(f64::from),
        SmartField::BitDepth => match t.format {
            Some(auris_core::AudioFormat::Pcm { bits, .. }) => Some(f64::from(bits)),
            _ => None,
        },
        SmartField::SampleRate => match t.format {
            Some(auris_core::AudioFormat::Pcm { sample_rate, .. })
            | Some(auris_core::AudioFormat::Dsd { sample_rate, .. }) => {
                Some(f64::from(sample_rate))
            }
            None => None,
        },
        _ => None,
    }
}

/// Does a rule match the track?
fn smart_rule_match(r: &SmartRule, t: &Track) -> bool {
    if r.field == SmartField::HasCover {
        let v = r.value.as_bool().unwrap_or(false);
        return match r.op {
            SmartOp::Eq => t.has_cover == v,
            SmartOp::Ne => t.has_cover != v,
            _ => false,
        };
    }
    if let Some(n) = smart_field_num(t, r.field) {
        let v = r
            .value
            .as_f64()
            .or_else(|| r.value.as_str().and_then(|s| s.parse::<f64>().ok()));
        return match (v, r.op) {
            (Some(v), SmartOp::Eq) => n == v,
            (Some(v), SmartOp::Ne) => n != v,
            (Some(v), SmartOp::Gt) => n > v,
            (Some(v), SmartOp::Lt) => n < v,
            (Some(v), SmartOp::Gte) => n >= v,
            (Some(v), SmartOp::Lte) => n <= v,
            // numeric field present but non-numeric value: eq fails, ne succeeds
            (None, SmartOp::Ne) => true,
            _ => false,
        };
    }
    let sl = smart_field_str(t, r.field)
        .map(|s| s.to_lowercase())
        .unwrap_or_default();
    let v = r
        .value
        .as_str()
        .map(|s| s.to_lowercase())
        .unwrap_or_default();
    match r.op {
        SmartOp::Eq => sl == v,
        SmartOp::Ne => sl != v,
        SmartOp::Contains => !v.is_empty() && sl.contains(&v),
        SmartOp::Gt => sl > v,
        SmartOp::Lt => sl < v,
        SmartOp::Gte => sl >= v,
        SmartOp::Lte => sl <= v,
    }
}

/// Evaluates rules (#98) over a set of tracks: filter (AND/OR), sort, limit.
pub fn eval_smart_tracks(tracks: Vec<Track>, rules: &SmartRules) -> Vec<Track> {
    let mut out: Vec<Track> = tracks
        .into_iter()
        .filter(|t| smart_match(rules, t))
        .collect();
    if let Some(s) = &rules.sort {
        smart_sort(&mut out, s);
    }
    if let Some(l) = rules.limit {
        out.truncate(l);
    }
    out
}

fn smart_match(rules: &SmartRules, t: &Track) -> bool {
    if rules.rules.is_empty() {
        return true;
    }
    if rules.match_all {
        rules.rules.iter().all(|r| smart_rule_match(r, t))
    } else {
        rules.rules.iter().any(|r| smart_rule_match(r, t))
    }
}

/// Heterogeneous sort key: bool < number < string.
#[derive(Debug, PartialEq, PartialOrd)]
enum SmartKey {
    B(bool),
    N(f64),
    S(String),
}

fn smart_key(t: &Track, f: SmartField) -> SmartKey {
    if f == SmartField::HasCover {
        return SmartKey::B(t.has_cover);
    }
    match smart_field_num(t, f) {
        Some(n) => SmartKey::N(n),
        None => SmartKey::S(
            smart_field_str(t, f)
                .map(|s| s.to_lowercase())
                .unwrap_or_default(),
        ),
    }
}

fn smart_sort(out: &mut [Track], s: &SmartSort) {
    out.sort_by(|a, b| {
        let ord = smart_key(a, s.field)
            .partial_cmp(&smart_key(b, s.field))
            .unwrap_or(std::cmp::Ordering::Equal);
        if s.desc { ord.reverse() } else { ord }
    });
}

/// Blocking scan of a source: recursive walk + probe of each audio file.
/// Worker count for the parallel probe loop (#319): bounded by the CPU cores.
fn probe_workers() -> usize {
    std::thread::available_parallelism()
        .map(|n| n.get())
        .unwrap_or(4)
        .clamp(2, 8)
}

/// Concurrency of the directory walk (#319).
const COLLECT_CONCURRENCY: usize = 8;

async fn scan_source_blocking(
    db: sled::Db,
    sources: Arc<SourcesManager>,
    status: Arc<Mutex<ScanStatus>>,
    source_id: String,
) {
    {
        let mut st = status.lock().unwrap();
        st.phase = ScanPhase::Collect;
        st.total = 0;
        st.scanned = 0;
        st.current = None;
    }
    let uris: Arc<Mutex<Vec<String>>> = Arc::new(Mutex::new(Vec::new()));
    collect_audio(&sources, &source_id, "", 0, &uris, &status).await;
    let uris = std::mem::take(&mut *uris.lock().unwrap());
    let total = uris.len();
    {
        let mut st = status.lock().unwrap();
        st.total = total;
        st.phase = ScanPhase::Probe;
    }
    // Probe files concurrently (#319): ffprobe runs as a subprocess, so several
    // workers speed up large libraries a lot. Counts stay exact via an atomic.
    let workers = probe_workers();
    let scanned = Arc::new(std::sync::atomic::AtomicUsize::new(0));
    futures_util::stream::iter(uris)
        .for_each_concurrent(workers, |uri| {
            let db = db.clone();
            let sources = sources.clone();
            let status = status.clone();
            let scanned = scanned.clone();
            let sid = source_id.clone();
            async move {
                {
                    let st = status.lock().unwrap();
                    if !st.running {
                        return; // cancelled
                    }
                }
                let n = scanned.fetch_add(1, std::sync::atomic::Ordering::Relaxed) + 1;
                {
                    let mut st = status.lock().unwrap();
                    st.scanned = n;
                    st.current = Some(uri.clone());
                }
                if n.is_multiple_of(25) {
                    tracing::info!("scan {sid}: {n}/{total}");
                }
                if let Err(e) = probe_and_store(&db, &sources, &uri).await {
                    tracing::warn!("probe {uri}: {e}");
                    let mut st = status.lock().unwrap();
                    st.errors += 1;
                    st.last_error = Some(format!("{uri}: {e}"));
                } else {
                    status.lock().unwrap().added += 1;
                }
            }
        })
        .await;
    let mut st = status.lock().unwrap();
    st.phase = ScanPhase::Done;
    st.current = None;
    st.running = false;
    st.finished_at = Some(chrono::Utc::now().timestamp());
    tracing::info!(
        "scan {source_id} termine: {} ajoutes, {} erreurs",
        st.added,
        st.errors
    );
}

/// Recursive walk of a source, collects the URIs of audio files.
/// Subdirectories are walked concurrently and `total` grows as files are
/// discovered, so the UI can show live progress during this phase (#319).
async fn collect_audio(
    sources: &Arc<SourcesManager>,
    source_id: &str,
    path: &str,
    depth: usize,
    out: &Arc<Mutex<Vec<String>>>,
    status: &Arc<Mutex<ScanStatus>>,
) {
    if depth > 12 {
        return;
    }
    let uri = make_uri(source_id, path);
    let entries = match sources.browse(&uri).await {
        Ok(e) => e,
        Err(e) => {
            tracing::warn!("browse {uri}: {e}");
            return;
        }
    };
    let mut dirs: Vec<String> = Vec::new();
    for e in entries {
        if e.is_dir {
            let p = if path.is_empty() {
                e.name.clone()
            } else {
                format!("{path}/{}", e.name)
            };
            dirs.push(p);
        } else if e.is_audio {
            let p = format!("{path}/{}", e.name);
            let p = p.trim_start_matches('/').to_string();
            out.lock().unwrap().push(make_uri(source_id, &p));
            status.lock().unwrap().total += 1;
        }
    }
    futures_util::stream::iter(dirs)
        .for_each_concurrent(COLLECT_CONCURRENCY, |p| {
            let sources = sources.clone();
            let out = out.clone();
            let status = status.clone();
            async move {
                collect_audio(&sources, source_id, &p, depth + 1, &out, &status).await;
            }
        })
        .await;
}

/// Probes a file and records it in the index.
async fn probe_and_store(db: &sled::Db, sources: &Arc<SourcesManager>, uri: &str) -> Result<()> {
    let reader = sources.open_uri(uri).await?;
    let ext = uri
        .rsplit('.')
        .next()
        .unwrap_or("")
        .split(['?', '#'])
        .next()
        .unwrap_or("")
        .to_string();
    // Local path if available: ffprobe probes the file directly (#54).
    let local_path = sources.local_path_for_uri(uri);
    let (meta, _spec, dur) = probe_meta_with_path(reader, &ext, local_path)?;
    let (source_id, rel) =
        auris_sources::parse_src_uri(uri).ok_or_else(|| AurisError::InvalidUri(uri.into()))?;
    let mut t = Track::new(uri.to_string(), source_id);
    if let Some(v) = &meta.title {
        t.title = v.clone();
    }
    if let Some(v) = &meta.artist {
        t.artist = v.clone();
    }
    if let Some(v) = &meta.album {
        t.album = v.clone();
    }
    t.album_artist = meta
        .album_artist
        .clone()
        .or(meta.artist.clone())
        .unwrap_or_else(|| "Artiste inconnu".into());
    t.track_number = meta.track_number;
    t.disc_number = meta.disc_number;
    t.year = meta.year;
    t.genre = meta.genre.clone();
    // For DSD (DSF/DFF), the duration comes from the header's samples field,
    // not from the tagged metadata.
    t.duration_secs = meta.duration_secs.or(dur);
    t.format = meta.format;
    t.has_cover = meta.has_cover;
    // extended credits (#73)
    t.composer = meta.composer.clone();
    t.producer = meta.producer.clone();
    t.label = meta.label.clone();
    t.publisher = meta.publisher.clone();
    t.isrc = meta.isrc.clone();
    t.copyright = meta.copyright.clone();
    t.lyrics = meta.lyrics.clone();
    t.mb_track_id = meta.mb_track_id.clone();
    // AI badge (#122): conservative heuristic on the title
    t.ai_flag = if auris_core::detect_ai_title(&t.title) {
        Some(true)
    } else {
        None
    };
    t.finalize_keys();

    let tracks = db
        .open_tree(TREE_TRACKS)
        .map_err(|e| AurisError::Storage(e.to_string()))?;
    let by_uri = db
        .open_tree(TREE_BY_URI)
        .map_err(|e| AurisError::Storage(e.to_string()))?;
    let covers = db
        .open_tree(TREE_COVERS)
        .map_err(|e| AurisError::Storage(e.to_string()))?;
    let albums = db
        .open_tree(TREE_ALBUMS)
        .map_err(|e| AurisError::Storage(e.to_string()))?;
    let album_by_key = db
        .open_tree(TREE_ALBUM_BY_KEY)
        .map_err(|e| AurisError::Storage(e.to_string()))?;
    let artists = db
        .open_tree(TREE_ARTISTS)
        .map_err(|e| AurisError::Storage(e.to_string()))?;
    let artist_by_key = db
        .open_tree(TREE_ARTIST_BY_KEY)
        .map_err(|e| AurisError::Storage(e.to_string()))?;

    // idempotent: an already indexed URI reuses its id (no duplicate on re-scan)
    let existing: Option<String> = by_uri
        .get(uri.as_bytes())
        .map_err(se)?
        .map(|v| dec(&v))
        .transpose()?;
    let is_new = existing.is_none();
    if let Some(id) = existing {
        t.id = id;
    }

    if is_new {
        // artist
        let artist_id = match artist_by_key.get(t.artist_key.as_bytes()).map_err(se)? {
            Some(v) => dec::<String>(&v)?,
            None => {
                let id = uuid::Uuid::new_v4().to_string();
                artist_by_key
                    .insert(t.artist_key.as_bytes(), enc(&id)?)
                    .map_err(se)?;
                artists
                    .insert(
                        id.as_bytes(),
                        enc(&Artist {
                            id: id.clone(),
                            name: t.album_artist.clone(),
                            album_count: 0,
                            cover_track_id: if t.has_cover {
                                Some(t.id.clone())
                            } else {
                                None
                            },
                        })?,
                    )
                    .map_err(se)?;
                id
            }
        };

        // album
        let album_id = match album_by_key.get(t.album_key.as_bytes()).map_err(se)? {
            Some(v) => dec::<String>(&v)?,
            None => {
                let id = uuid::Uuid::new_v4().to_string();
                album_by_key
                    .insert(t.album_key.as_bytes(), enc(&id)?)
                    .map_err(se)?;
                albums
                    .insert(
                        id.as_bytes(),
                        enc(&Album {
                            id: id.clone(),
                            title: t.album.clone(),
                            artist: t.album_artist.clone(),
                            year: t.year,
                            cover_track_id: None,
                            track_count: 0,
                            duration_secs: 0.0,
                            label: t.label.clone(),
                            publisher: t.publisher.clone(),
                            copyright: t.copyright.clone(),
                        })?,
                    )
                    .map_err(se)?;
                id
            }
        };

        // updates the album/artist aggregates
        if let Some(v) = albums.get(album_id.as_bytes()).map_err(se)? {
            let mut a: Album = dec(&v)?;
            a.track_count += 1;
            a.duration_secs += t.duration_secs.unwrap_or(0.0);
            if a.cover_track_id.is_none() && t.has_cover {
                a.cover_track_id = Some(t.id.clone());
            }
            merge_album_credits(&mut a, &t);
            albums.insert(album_id.as_bytes(), enc(&a)?).map_err(se)?;
        }
        if let Some(v) = artists.get(artist_id.as_bytes()).map_err(se)? {
            let mut a: Artist = dec(&v)?;
            // count of distinct albums of the artist
            let n = album_by_key
                .iter()
                .filter_map(|r| r.ok())
                .filter(|(k, _)| {
                    // album key starting with "<artist_key>|"
                    k.starts_with(format!("{}|", t.artist_key).as_bytes())
                })
                .count();
            a.album_count = n;
            if a.cover_track_id.is_none() && t.has_cover {
                a.cover_track_id = Some(t.id.clone());
            }
            artists.insert(artist_id.as_bytes(), enc(&a)?).map_err(se)?;
        }
    } // end if is_new

    if let Some(c) = &meta.cover {
        covers.insert(t.id.as_bytes(), c.clone()).map_err(se)?;
    }
    by_uri.insert(uri.as_bytes(), enc(&t.id)?).map_err(se)?;
    tracks.insert(t.id.as_bytes(), enc(&t)?).map_err(se)?;
    let _ = rel;
    Ok(())
}

/// Deletes all tracks of a source (clean rescan).
pub fn purge_source(db: &sled::Db, source_id: &str) -> Result<usize> {
    let tracks = db
        .open_tree(TREE_TRACKS)
        .map_err(|e| AurisError::Storage(e.to_string()))?;
    let by_uri = db
        .open_tree(TREE_BY_URI)
        .map_err(|e| AurisError::Storage(e.to_string()))?;
    let covers = db
        .open_tree(TREE_COVERS)
        .map_err(|e| AurisError::Storage(e.to_string()))?;
    let mut ids: Vec<String> = Vec::new();
    let mut uris: Vec<Vec<u8>> = Vec::new();
    for (_, v) in tracks.iter().flatten() {
        if let Ok(t) = dec::<Track>(&v)
            && t.source_id == source_id
        {
            ids.push(t.id.clone());
            uris.push(t.uri.clone().into_bytes());
        }
    }
    let n = ids.len();
    for id in &ids {
        tracks.remove(id.as_bytes()).map_err(se)?;
        covers.remove(id.as_bytes()).map_err(se)?;
    }
    for u in &uris {
        by_uri.remove(u).map_err(se)?;
    }
    Ok(n)
}

/// HashMap utility for API responses.
pub type TrackMap = HashMap<String, Track>;

// ---------- backup / restore (#40) ----------

impl Library {
    /// Replaces favorites (backup restore).
    pub fn restore_favorites(&self, f: &Favorites) -> Result<()> {
        self.save_favorites(f)
    }

    /// Replaces pins (backup restore).
    pub fn restore_pins(&self, p: &Pins) -> Result<()> {
        self.save_pins(p)
    }

    /// Replaces the playback history (backup restore).
    pub fn restore_history(&self, h: &[HistoryEntry]) -> Result<()> {
        self.tree(TREE_HISTORY)
            .insert(HISTORY_KEY, enc(&h.to_vec())?)
            .map_err(se)?;
        Ok(())
    }

    /// Adds/replaces playlists (backup restore).
    pub fn restore_playlists(&self, ps: &[Playlist]) -> Result<()> {
        for p in ps {
            self.tree(TREE_PLAYLISTS)
                .insert(p.id.as_bytes(), enc(p)?)
                .map_err(se)?;
        }
        Ok(())
    }

    /// Adds/replaces share links (backup restore).
    pub fn restore_shares(&self, ss: &[ShareLink]) -> Result<()> {
        for s in ss {
            self.tree(TREE_SHARES)
                .insert(s.token.as_bytes(), enc(s)?)
                .map_err(se)?;
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn album_key_of_delegue_a_album_key_for_559() {
        let a = Album {
            id: "al1".into(),
            title: "What's Going On [Deluxe Edition], Disc 2".into(),
            artist: "Marvin Gaye".into(),
            year: Some(1971),
            cover_track_id: None,
            track_count: 2,
            duration_secs: 0.0,
            label: None,
            publisher: None,
            copyright: None,
        };
        // multi-disc normalization must match the track key (#559)
        assert_eq!(
            album_key_of(&a),
            Track::album_key_for("Marvin Gaye", "What's Going On (Deluxe Edition)")
        );
    }
    fn track_with_credits() -> Track {
        let mut t = Track::new("src://s/a.flac".into(), "s".into());
        t.label = Some("Deutsche Grammophon".into());
        t.publisher = Some("DG".into());
        t.copyright = Some("© 2018".into());
        t
    }

    #[test]
    fn credits_album_remplis_depuis_la_piste() {
        let mut a = Album {
            id: "a1".into(),
            title: "Album".into(),
            artist: "Artiste".into(),
            year: None,
            cover_track_id: None,
            track_count: 0,
            duration_secs: 0.0,
            label: None,
            publisher: None,
            copyright: None,
        };
        merge_album_credits(&mut a, &track_with_credits());
        assert_eq!(a.label.as_deref(), Some("Deutsche Grammophon"));
        assert_eq!(a.publisher.as_deref(), Some("DG"));
        assert_eq!(a.copyright.as_deref(), Some("© 2018"));
        // a second track does not overwrite
        let mut t2 = Track::new("src://s/b.flac".into(), "s".into());
        t2.label = Some("Autre label".into());
        merge_album_credits(&mut a, &t2);
        assert_eq!(a.label.as_deref(), Some("Deutsche Grammophon"));
    }

    fn mk_track(
        title: &str,
        artist: &str,
        genre: Option<&str>,
        year: Option<u32>,
        secs: f64,
    ) -> Track {
        let mut t = Track::new(format!("src://s/{title}.flac"), "s".into());
        t.title = title.into();
        t.artist = artist.into();
        t.genre = genre.map(str::to_string);
        t.year = year;
        t.duration_secs = Some(secs);
        t
    }

    fn rule(field: SmartField, op: SmartOp, value: serde_json::Value) -> SmartRule {
        SmartRule { field, op, value }
    }

    #[test]
    fn smart_playlist_filtre_et_tri() {
        let tracks = vec![
            mk_track("A", "X", Some("Jazz"), Some(1975), 200.0),
            mk_track("B", "Y", Some("Rock"), Some(1990), 300.0),
            mk_track("C", "X", Some("Jazz"), Some(1985), 100.0),
        ];
        // genre=Jazz AND year>1980, sort year desc, limit 10
        let rules = SmartRules {
            match_all: true,
            rules: vec![
                rule(SmartField::Genre, SmartOp::Eq, "jazz".into()),
                rule(SmartField::Year, SmartOp::Gt, 1980.into()),
            ],
            sort: Some(SmartSort {
                field: SmartField::Year,
                desc: true,
            }),
            limit: Some(10),
        };
        let out = eval_smart_tracks(tracks.clone(), &rules);
        assert_eq!(out.len(), 1);
        assert_eq!(out[0].title, "C");
        // OR: Jazz or Rock -> 3, sort duration asc
        let rules = SmartRules {
            match_all: false,
            rules: vec![
                rule(SmartField::Genre, SmartOp::Eq, "jazz".into()),
                rule(SmartField::Genre, SmartOp::Eq, "rock".into()),
            ],
            sort: Some(SmartSort {
                field: SmartField::DurationSecs,
                desc: false,
            }),
            limit: None,
        };
        let out = eval_smart_tracks(tracks.clone(), &rules);
        assert_eq!(
            out.iter().map(|t| t.title.as_str()).collect::<Vec<_>>(),
            ["C", "A", "B"]
        );
        // limit
        let mut rules = rules.clone();
        rules.limit = Some(2);
        let out = eval_smart_tracks(tracks, &rules);
        assert_eq!(out.len(), 2);
    }

    #[test]
    fn smart_playlist_contains_et_champ_absent() {
        let tracks = vec![
            mk_track("The Best Of", "X", None, None, 10.0),
            mk_track("Other", "Y", None, None, 20.0),
        ];
        // title contains "best" (case-insensitive)
        let rules = SmartRules {
            match_all: true,
            rules: vec![rule(SmartField::Title, SmartOp::Contains, "BEST".into())],
            sort: None,
            limit: None,
        };
        let out = eval_smart_tracks(tracks.clone(), &rules);
        assert_eq!(out.len(), 1);
        assert_eq!(out[0].title, "The Best Of");
        // genre missing: eq "" matches tracks without genre, ne "" does not
        let rules = SmartRules {
            match_all: true,
            rules: vec![rule(SmartField::Genre, SmartOp::Ne, "jazz".into())],
            sort: None,
            limit: None,
        };
        assert_eq!(eval_smart_tracks(tracks.clone(), &rules).len(), 2);
    }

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
