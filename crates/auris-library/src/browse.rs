//! Browsing the index: tracks, albums, artists, genre/decade facets and
//! global stats, memoized for the UI.

use std::collections::HashMap;
use std::sync::Arc;

use auris_core::{Album, Artist, DecadeFacet, GenreFacet, LibraryStats, MutexExt, Track, fold};

use crate::index::album_key_of;
use crate::{
    Library, TREE_ALBUM_BY_KEY, TREE_ALBUMS, TREE_ARTIST_BY_KEY, TREE_ARTISTS, TREE_BY_URI,
    TREE_TRACKS, dec,
};

const TTL_TRACKS: std::time::Duration = std::time::Duration::from_secs(10);
const TTL_ALBUMS: std::time::Duration = std::time::Duration::from_secs(30);
const TTL_ARTISTS: std::time::Duration = std::time::Duration::from_secs(30);
const TTL_FACETS: std::time::Duration = std::time::Duration::from_secs(60);

impl Library {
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
        self.shared_tracks().as_ref().clone()
    }

    /// The list of `tracks()` without the copy, to read it once.
    fn shared_tracks(&self) -> Arc<Vec<Track>> {
        {
            let m = self.memo.lock_or_recover();
            if let Some((at, v)) = &m.tracks
                && at.elapsed() < TTL_TRACKS
            {
                return v.clone();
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
        self.memo.lock_or_recover().tracks = Some((std::time::Instant::now(), arc.clone()));
        arc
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
        let ql = q.map(|s| fold(s.trim())).filter(|s| !s.is_empty());
        let filtered: Vec<Track> = match &ql {
            Some(ql) => all
                .into_iter()
                .filter(|t| {
                    fold(&t.title).contains(ql)
                        || fold(&t.artist).contains(ql)
                        || fold(&t.album_artist).contains(ql)
                        || fold(&t.album).contains(ql)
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

    pub fn albums(&self) -> Vec<Album> {
        {
            let m = self.memo.lock_or_recover();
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
        self.memo.lock_or_recover().albums = Some((std::time::Instant::now(), arc.clone()));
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

    /// Id of the album of a track, as `album()` takes it. `None` when the index
    /// has no such album: track played outside a scan, streaming track (#926).
    pub fn album_id_of(&self, t: &Track) -> Option<String> {
        self.id_by_key(TREE_ALBUM_BY_KEY, &t.album_key)
    }

    /// Id of an artist, as `artist()` takes it. Only album artists have one.
    pub fn artist_id_by_name(&self, name: &str) -> Option<String> {
        self.id_by_key(TREE_ARTIST_BY_KEY, &name.to_lowercase())
    }

    fn id_by_key(&self, tree: &str, key: &str) -> Option<String> {
        dec(&self.tree(tree).get(key.as_bytes()).ok()??).ok()
    }

    /// Date each album entered the library, by album key: the oldest
    /// `added_at` of its tracks. One pass over the index, for a whole list.
    pub fn album_dates(&self) -> HashMap<String, i64> {
        let mut dates: HashMap<String, i64> = HashMap::new();
        for t in self.shared_tracks().iter() {
            match dates.get_mut(&t.album_key) {
                Some(date) => *date = t.added_at.min(*date),
                None => {
                    dates.insert(t.album_key.clone(), t.added_at);
                }
            }
        }
        dates
    }

    pub fn artists(&self) -> Vec<Artist> {
        {
            let m = self.memo.lock_or_recover();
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
        self.memo.lock_or_recover().artists = Some((std::time::Instant::now(), arc.clone()));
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
            let m = self.memo.lock_or_recover();
            if let Some((at, v)) = &m.genres
                && at.elapsed() < TTL_FACETS
            {
                return v.as_ref().clone();
            }
        }
        let out = self.genres_uncached();
        let arc = Arc::new(out);
        self.memo.lock_or_recover().genres = Some((std::time::Instant::now(), arc.clone()));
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
            let m = self.memo.lock_or_recover();
            if let Some((at, v)) = &m.decades
                && at.elapsed() < TTL_FACETS
            {
                return v.as_ref().clone();
            }
        }
        let out = self.decades_uncached();
        let arc = Arc::new(out);
        self.memo.lock_or_recover().decades = Some((std::time::Instant::now(), arc.clone()));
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
