//! Search over the index: plain track search and search grouped by type.

use std::collections::HashMap;

use auris_core::{Album, Artist, Playlist, SearchGroup, SearchResults, Track, fold};

use crate::Library;
use crate::index::album_key_of;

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
