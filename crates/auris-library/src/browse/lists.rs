//! Lists built from the whole library, read page by page: albums by date,
//! plays, year or genre, random tracks. Only the page asked for is copied.

use std::cell::OnceCell;
use std::cmp::Reverse;
use std::collections::HashMap;
use std::hash::{BuildHasher, RandomState};

use auris_core::{Album, AlbumFacts, AlbumList, Track};

use super::{genre_key, genre_tags, has_genre};
use crate::Library;
use crate::index::{album_key_of, album_key_of_track, same_album};

impl Library {
    /// `count` albums of a list, after the first `offset` ones.
    pub fn album_list(&self, list: AlbumList, offset: usize, count: usize) -> Vec<Album> {
        let albums = self.shared_albums();
        let mut found: Vec<&Album> = albums.iter().collect();
        let title = |a: &&Album| a.title.to_lowercase();
        match list {
            AlbumList::ByName => found.sort_by_cached_key(title),
            AlbumList::ByArtist => {
                found.sort_by_cached_key(|a| (a.artist.to_lowercase(), title(a)))
            }
            AlbumList::Newest => {
                let facts = self.album_facts();
                let added_at = |a: &&Album| facts.get(&album_key_of(a)).map(|f| f.added_at);
                found.sort_by_cached_key(|a| Reverse(added_at(a)));
            }
            AlbumList::Recent => {
                let played = self.played_albums();
                found = pick(&albums, played.iter().map(|(id, _)| id));
            }
            AlbumList::Frequent => {
                let mut played = self.played_albums();
                played.sort_by_key(|&(_, plays)| Reverse(plays));
                found = pick(&albums, played.iter().map(|(id, _)| id));
            }
            AlbumList::ByYear(from, to) => {
                let years = from.min(to)..=from.max(to);
                found.retain(|a| a.year.is_some_and(|y| years.contains(&y)));
                found.sort_by_cached_key(title);
                if from <= to {
                    found.sort_by_key(|a| a.year);
                } else {
                    found.sort_by_key(|a| Reverse(a.year));
                }
            }
            AlbumList::ByGenre(genre) => {
                let (facts, genre) = (self.album_facts(), genre_key(genre));
                found.retain(|a| {
                    let facts = facts.get(&album_key_of(a));
                    facts.is_some_and(|f| f.genres.iter().any(|g| genre_key(g) == genre))
                });
                found.sort_by_cached_key(title);
            }
            AlbumList::Starred => found = pick(&albums, &self.favorites().albums),
            AlbumList::Random => shuffle(&mut found, |a| &a.id),
        }
        page(found, offset, count)
    }

    /// `count` tracks drawn at random, others at each call. A track without a
    /// year is outside any range of years.
    pub fn random_tracks(
        &self,
        genre: Option<&str>,
        from_year: Option<u32>,
        to_year: Option<u32>,
        count: usize,
    ) -> Vec<Track> {
        let genre = genre.map(genre_key);
        let tracks = self.shared_tracks();
        let mut found: Vec<&Track> = tracks
            .iter()
            .filter(|t| from_year.is_none_or(|from| t.year.is_some_and(|y| y >= from)))
            .filter(|t| to_year.is_none_or(|to| t.year.is_some_and(|y| y <= to)))
            .filter(|t| genre.as_ref().is_none_or(|g| has_genre(t, g)))
            .collect();
        shuffle(&mut found, |t| &t.id);
        page(found, 0, count)
    }

    /// Facts of every album, by album key. One pass over the index, for a
    /// whole list.
    pub fn album_facts(&self) -> HashMap<String, AlbumFacts> {
        let plays = self.last_plays();
        let mut albums: HashMap<String, AlbumFacts> = HashMap::new();
        for tracks in self.shared_tracks().chunk_by(same_album) {
            let facts = albums
                .entry(album_key_of_track(&tracks[0]))
                .or_insert_with(|| AlbumFacts {
                    added_at: tracks[0].added_at,
                    genres: Vec::new(),
                    last_played: None,
                });
            for t in tracks {
                facts.added_at = facts.added_at.min(t.added_at);
                facts.last_played = facts.last_played.max(plays.get(&t.id).copied());
                for genre in genre_tags(t) {
                    let known = |g: &String| genre_key(g) == genre_key(&genre);
                    if !facts.genres.iter().any(known) {
                        facts.genres.push(genre);
                    }
                }
            }
        }
        albums
    }

    /// Date of the last play of each track of the history, by track id.
    pub fn last_plays(&self) -> HashMap<String, i64> {
        let mut plays = HashMap::new();
        for play in self.history(usize::MAX) {
            // most recent first
            plays.entry(play.track_id).or_insert(play.played_at);
        }
        plays
    }

    /// Date of the last track added. `None` for an empty library.
    pub fn last_added_at(&self) -> Option<i64> {
        self.shared_tracks().iter().map(|t| t.added_at).max()
    }

    /// Ids of the albums of the history and their number of plays, the last
    /// one played first.
    fn played_albums(&self) -> Vec<(String, usize)> {
        let by_title = OnceCell::new();
        let mut albums: Vec<(String, usize)> = Vec::new();
        for (t, _) in self.history_tracks(usize::MAX) {
            let Some(id) = self.album_id_of(&t, &by_title) else {
                continue;
            };
            match albums.iter_mut().find(|(known, _)| *known == id) {
                Some((_, plays)) => *plays += 1,
                None => albums.push((id, 1)),
            }
        }
        albums
    }
}

/// Copies one page of a list.
pub(crate) fn page<T: Clone>(found: Vec<&T>, offset: usize, count: usize) -> Vec<T> {
    let page = found.into_iter().skip(offset).take(count);
    page.cloned().collect()
}

/// The albums with these ids, in the order of the ids; unknown ids are left out.
fn pick<'a, 'b>(albums: &'a [Album], ids: impl IntoIterator<Item = &'b String>) -> Vec<&'a Album> {
    let by_id: HashMap<&str, &Album> = albums.iter().map(|a| (a.id.as_str(), a)).collect();
    let found = ids.into_iter().filter_map(|id| by_id.get(id.as_str()));
    found.copied().collect()
}

/// `RandomState` has other keys each time, hence another order.
fn shuffle<T>(found: &mut [&T], id: impl Fn(&T) -> &String) {
    let draw = RandomState::new();
    found.sort_by_cached_key(|item| draw.hash_one(id(item)));
}
