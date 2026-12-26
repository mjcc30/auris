//! Search over the index: plain track search, search grouped by type, and the
//! same search page by page.

use std::collections::{HashMap, HashSet};
use std::sync::Arc;

use auris_core::search_semantic::{query_terms, score_fields, track_fields};
use auris_core::{Album, Artist, Playlist, SearchGroup, SearchResults, Track, fold};

use crate::Library;
use crate::browse::page;
use crate::index::{album_key_of, album_key_of_track, same_album};

impl Library {
    pub fn search(&self, q: &str) -> Vec<Track> {
        let q = fold(q);
        self.tracks()
            .into_iter()
            .filter(|t| {
                fold(&t.title).contains(&q)
                    || fold(&t.artist).contains(&q)
                    || fold(&t.album).contains(&q)
                    || t.genre
                        .as_deref()
                        .map(|g| fold(g).contains(&q))
                        .unwrap_or(false)
            })
            .collect()
    }

    /// A track with lyrics in its tags, by title and, unless empty, artist.
    pub fn track_with_lyrics(&self, artist: &str, title: &str) -> Option<Track> {
        let (artist, title) = (fold(artist), fold(title));
        let tracks = self.shared_tracks();
        let found = tracks.iter().find(|t| {
            t.lyrics.as_deref().is_some_and(|l| !l.trim().is_empty())
                && fold(&t.title) == title
                && (artist.is_empty() || fold(&t.artist) == artist)
        });
        found.cloned()
    }

    /// Search grouped by type, Nova-style (#71): tracks, albums, artists, playlists.
    /// `source_id` restricts the search to one source (albums/artists/playlists filtered
    /// accordingly). Each group is capped at `SEARCH_CAP` items, `total` keeps the
    /// true count. Embedded semantic ranking (#38): field-weighted BM25-lite,
    /// synonym/mood expansion, fuzzy matching by trigrams.
    pub fn search_grouped(&self, q: &str, source_id: Option<&str>) -> SearchResults {
        let src = source_id.map(str::trim).filter(|s| !s.is_empty());
        let terms = query_terms(q);
        let all = self.shared_tracks();
        let tracks: Vec<&Track> = all
            .iter()
            .filter(|t| src.is_none_or(|s| t.source_id == s))
            .collect();

        // Keys of the albums/artists present in the filtered source (all tracks).
        let src_album_keys: Option<HashSet<String>> = src.map(|_| {
            let albums = tracks.chunk_by(|a, b| same_album(a, b));
            albums.map(|t| album_key_of_track(t[0])).collect()
        });
        let src_artist_keys: HashSet<&str> = tracks.iter().map(|t| t.artist_key.as_str()).collect();
        let albums = self.shared_albums();
        let albums: Vec<&Album> = albums
            .iter()
            .filter(|a| {
                let keys = src_album_keys.as_ref();
                keys.is_none_or(|keys| keys.contains(&album_key_of(a)))
            })
            .collect();
        let artists = self.shared_artists();
        let artists: Vec<&Artist> = artists
            .iter()
            .filter(|a| src.is_none() || src_artist_keys.contains(a.name.to_lowercase().as_str()))
            .collect();
        let track_src: HashMap<&str, &str> = all
            .iter()
            .map(|t| (t.id.as_str(), t.source_id.as_str()))
            .collect();
        let playlists = self.playlists();
        let playlists: Vec<&Playlist> = playlists
            .iter()
            .filter(|p| match src {
                None => true,
                Some(s) => p
                    .track_ids
                    .iter()
                    .any(|id| track_src.get(id.as_str()) == Some(&s)),
            })
            .collect();

        SearchResults {
            tracks: cap_group(rank_tracks(&terms, tracks)),
            albums: cap_group(rank_albums(&terms, albums)),
            artists: cap_group(rank_artists(&terms, artists)),
            playlists: cap_group(rank(
                &terms,
                playlists,
                |p| score_fields(&terms, &[(&p.name, 3.0)]),
                |p| &p.name,
            )),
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

    /// `count` artists of the search of `search_grouped`, after the first
    /// `offset` ones, without its cap. An empty query gives all of them, in the
    /// order of `artists()`: it stays the same from one page to the next.
    pub fn search_artists(&self, q: &str, offset: usize, count: usize) -> Vec<Artist> {
        search_page(q, offset, count, || self.shared_artists(), rank_artists)
    }

    /// Same as `search_artists`, for the albums.
    pub fn search_albums(&self, q: &str, offset: usize, count: usize) -> Vec<Album> {
        search_page(q, offset, count, || self.shared_albums(), rank_albums)
    }

    /// Same as `search_artists`, for the tracks.
    pub fn search_tracks(&self, q: &str, offset: usize, count: usize) -> Vec<Track> {
        search_page(q, offset, count, || self.shared_tracks(), rank_tracks)
    }
}

/// Weighted terms of a query, see `query_terms`.
type Terms = [(String, f64)];

fn search_page<T: Clone>(
    q: &str,
    offset: usize,
    count: usize,
    all: impl FnOnce() -> Arc<Vec<T>>,
    rank: for<'a> fn(&Terms, Vec<&'a T>) -> Vec<&'a T>,
) -> Vec<T> {
    if count == 0 {
        return Vec::new(); // not even the reading of the index
    }
    let all = all();
    let mut found: Vec<&T> = all.iter().collect();
    if !q.trim().is_empty() {
        found = rank(&query_terms(q), found);
    }
    page(found, offset, count)
}

fn rank_tracks<'a>(terms: &Terms, tracks: Vec<&'a Track>) -> Vec<&'a Track> {
    let score = |t: &Track| {
        let genre = t.genre.as_deref();
        let fields = track_fields(&t.title, &t.artist, &t.album_artist, &t.album, genre);
        score_fields(terms, &fields)
    };
    rank(terms, tracks, score, |t| &t.title)
}

fn rank_albums<'a>(terms: &Terms, albums: Vec<&'a Album>) -> Vec<&'a Album> {
    let score = |a: &Album| score_fields(terms, &[(&a.title, 3.0), (&a.artist, 2.0)]);
    rank(terms, albums, score, |a| &a.title)
}

fn rank_artists<'a>(terms: &Terms, artists: Vec<&'a Artist>) -> Vec<&'a Artist> {
    let score = |a: &Artist| score_fields(terms, &[(&a.name, 3.0)]);
    rank(terms, artists, score, |a| &a.name)
}

/// Items with a score, the best first, then by name.
fn rank<'a, T>(
    terms: &Terms,
    items: Vec<&'a T>,
    score: impl Fn(&T) -> f64,
    name: impl Fn(&T) -> &String,
) -> Vec<&'a T> {
    let mut scored: Vec<(f64, String, &T)> = items
        .into_iter()
        .map(|item| (score(item), item))
        .filter(|(s, _)| *s > 0.0 || terms.is_empty()) // empty q = everything, as before #38
        .map(|(s, item)| (s, name(item).to_lowercase(), item))
        .collect();
    scored.sort_by(|a, b| {
        b.0.partial_cmp(&a.0)
            .unwrap_or(std::cmp::Ordering::Equal)
            .then_with(|| a.1.cmp(&b.1))
    });
    scored.into_iter().map(|(_, _, item)| item).collect()
}

/// Capping of search result groups (#71).
/// Cap of items per search result group (exposed to the web).
pub const SEARCH_CAP: usize = 30;

fn cap_group<T: Clone>(found: Vec<&T>) -> SearchGroup<T> {
    SearchGroup {
        total: found.len(),
        items: page(found, 0, SEARCH_CAP),
    }
}
