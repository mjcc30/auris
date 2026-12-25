//! Lists read page by page (#1086): albums by date, plays, year or genre,
//! random tracks, and searches without the cap of the interface.

#[allow(dead_code)] // nothing to scan here
mod common;

use std::collections::HashSet;
use std::path::PathBuf;

use auris_core::{AlbumList, FavKind, HistoryEntry, Track};
use auris_library::{Library, SEARCH_CAP};

struct Fixture {
    root: PathBuf,
    lib: Library,
}

impl Drop for Fixture {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.root);
    }
}

/// Album, artist, year, date in the library, genre. Two tracks each.
const ALBUMS: [(&str, &str, Option<u32>, i64, &str); 5] = [
    ("Delta", "alpha", Some(1990), 4_000, "Rock"),
    ("charlie", "Alpha", Some(2000), 1_000, "Rock; Jazz"),
    ("Bravo", "Beta", Some(2010), 3_000, "jazz"),
    ("Able", "Beta", None, 2_000, "Pop"),
    ("Echo", "Beta", Some(2000), 5_000, "Pop"),
];

fn track(id: &str, artist: &str, album: &str) -> Track {
    let mut t = Track::new(format!("src://s/{id}.flac"), "s".into());
    t.id = id.into();
    t.title = format!("Song {id}");
    t.artist = artist.into();
    t.album_artist = artist.into();
    t.album = album.into();
    t.finalize_keys();
    t
}

fn library(tracks: impl IntoIterator<Item = Track>) -> Fixture {
    let root = common::tmp("lists");
    std::fs::create_dir_all(root.join("music")).unwrap();
    let lib = common::open(&root);
    for t in tracks {
        lib.upsert_track(&t).unwrap();
    }
    // no track of this source: only makes the entries, as a start does
    lib.purge_source("none").unwrap();
    Fixture { root, lib }
}

fn five_albums() -> Fixture {
    library(ALBUMS.iter().flat_map(|&(album, artist, year, at, genre)| {
        [1, 2].map(|n| {
            let mut t = track(&format!("{album}{n}"), artist, album);
            t.track_number = Some(n);
            t.year = year;
            t.genre = Some(genre.into());
            // the oldest track comes second
            t.added_at = at - i64::from(n);
            t
        })
    }))
}

impl Fixture {
    fn list(&self, list: AlbumList) -> Vec<String> {
        self.page(list, 0, usize::MAX)
    }

    fn page(&self, list: AlbumList, offset: usize, count: usize) -> Vec<String> {
        let albums = self.lib.album_list(list, offset, count);
        albums.into_iter().map(|a| a.title).collect()
    }

    fn play(&self, ids: &[&str]) {
        let plays = ids.iter().zip(1..).map(|(id, played_at)| HistoryEntry {
            track_id: id.to_string(),
            played_at,
        });
        self.lib
            .restore_history(&plays.collect::<Vec<_>>())
            .unwrap();
    }
}

#[test]
fn albums_are_sorted_without_their_case() {
    let f = five_albums();
    let by_name = ["Able", "Bravo", "charlie", "Delta", "Echo"];
    assert_eq!(f.list(AlbumList::ByName), by_name);
    let by_artist = ["charlie", "Delta", "Able", "Bravo", "Echo"];
    assert_eq!(f.list(AlbumList::ByArtist), by_artist);
    let newest = ["Echo", "Delta", "Bravo", "Able", "charlie"];
    assert_eq!(f.list(AlbumList::Newest), newest);
}

#[test]
fn pages_follow_each_other() {
    let f = five_albums();
    assert_eq!(f.page(AlbumList::ByName, 0, 2), ["Able", "Bravo"]);
    assert_eq!(f.page(AlbumList::ByName, 2, 2), ["charlie", "Delta"]);
    assert_eq!(f.page(AlbumList::ByName, 4, 2), ["Echo"]);
    assert!(f.page(AlbumList::ByName, 5, 2).is_empty());
    assert!(f.page(AlbumList::ByName, 0, 0).is_empty());
}

#[test]
fn a_range_of_years_goes_both_ways() {
    let f = five_albums();
    let years = |from, to| f.list(AlbumList::ByYear(from, to));
    assert_eq!(years(1990, 2010), ["Delta", "charlie", "Echo", "Bravo"]);
    assert_eq!(years(2010, 1990), ["Bravo", "charlie", "Echo", "Delta"]);
    assert_eq!(years(2000, 2000), ["charlie", "Echo"]);
    assert_eq!(years(1991, 1999), [""; 0]);
}

#[test]
fn a_genre_is_one_of_the_tag() {
    let f = five_albums();
    let genre = |g| f.list(AlbumList::ByGenre(g));
    assert_eq!(genre("JAZZ"), ["Bravo", "charlie"]);
    assert_eq!(genre("Rock"), ["charlie", "Delta"]);
    assert_eq!(genre("Rock; Jazz"), [""; 0]);
}

#[test]
fn played_albums_come_from_the_history() {
    let f = five_albums();
    assert!(f.list(AlbumList::Recent).is_empty());
    // a track that left the library is ignored
    f.play(&[
        "Bravo1", "Able1", "Bravo2", "gone", "Able2", "Bravo1", "Echo1",
    ]);
    assert_eq!(f.list(AlbumList::Recent), ["Echo", "Bravo", "Able"]);
    assert_eq!(f.list(AlbumList::Frequent), ["Bravo", "Able", "Echo"]);
    assert_eq!(f.page(AlbumList::Frequent, 1, 1), ["Able"]);

    let plays = f.lib.last_plays();
    assert_eq!((plays["Bravo1"], plays["Bravo2"]), (6, 3));
    let facts = f.lib.album_facts();
    let of = |artist, album| &facts[&Track::album_key_for(artist, album)];
    assert_eq!(of("Beta", "Bravo").last_played, Some(6));
    assert_eq!(of("Alpha", "Delta").last_played, None);
    assert_eq!(of("Alpha", "Delta").added_at, 3_998);
    assert_eq!(of("Alpha", "charlie").genres, ["Rock", "Jazz"]);
    assert_eq!(f.lib.last_added_at(), Some(4_999));
}

#[test]
fn starred_albums_keep_their_order() {
    let f = five_albums();
    let albums = f.lib.album_list(AlbumList::ByName, 0, 10);
    for n in [3, 0, 4] {
        f.lib
            .toggle_favorite(FavKind::Album, &albums[n].id)
            .unwrap();
    }
    f.lib.toggle_favorite(FavKind::Album, "gone").unwrap();
    assert_eq!(f.list(AlbumList::Starred), ["Delta", "Able", "Echo"]);
    assert_eq!(f.page(AlbumList::Starred, 1, 1), ["Able"]);
}

#[test]
fn a_draw_is_another_one_each_time() {
    let f = library((0..40).map(|n| {
        let mut t = track(&n.to_string(), "Alpha", &format!("Album {n}"));
        t.year = (n < 20).then_some(2000 + n);
        t.genre = (n % 2 == 0).then(|| "Rock;Pop".into());
        t
    }));
    assert_ne!(f.list(AlbumList::Random), f.list(AlbumList::Random));
    let all: HashSet<String> = f.list(AlbumList::Random).into_iter().collect();
    assert_eq!(all.len(), 40);

    let draw = |genre, from, to, count| -> Vec<String> {
        let tracks = f.lib.random_tracks(genre, from, to, count);
        tracks.into_iter().map(|t| t.id).collect()
    };
    let of = |genre, from, to| -> HashSet<String> {
        let ids = draw(genre, from, to, 100);
        let distinct: HashSet<String> = ids.iter().cloned().collect();
        assert_eq!(ids.len(), distinct.len());
        distinct
    };
    let set = |ids: &[&str]| ids.iter().map(|id| id.to_string()).collect();
    assert_ne!(draw(None, None, None, 100), draw(None, None, None, 100));
    assert_eq!(draw(None, None, None, 7).len(), 7);
    assert_eq!(of(None, None, None).len(), 40);
    assert_eq!(of(None, Some(2003), Some(2005)), set(&["3", "4", "5"]));
    assert_eq!(of(None, Some(2018), None), set(&["18", "19"]));
    assert_eq!(of(None, None, Some(2001)), set(&["0", "1"]));
    assert_eq!(of(Some("pop"), Some(2016), None), set(&["16", "18"]));
}

#[test]
fn a_search_has_pages_and_the_interface_its_cap() {
    let f = library((0..70).map(|n| {
        let mut t = track(
            &format!("{n}"),
            &format!("Artist {n}"),
            &format!("Album {n}"),
        );
        // the best ones are not the first of the library
        t.title = if n < 35 { "Other" } else { "Needle" }.into();
        t.album = format!("{} {n}", t.title);
        t.finalize_keys();
        t
    }));
    let best = f.lib.search_grouped("needle", None);
    assert_eq!((best.tracks.total, best.albums.total), (35, 35));
    assert_eq!(best.tracks.items.len(), SEARCH_CAP);

    let songs = |q, offset, count| -> Vec<String> {
        let tracks = f.lib.search_tracks(q, offset, count);
        tracks.into_iter().map(|t| t.id).collect()
    };
    let first: Vec<String> = best.tracks.items.into_iter().map(|t| t.id).collect();
    assert_eq!(songs("needle", 0, SEARCH_CAP), first);
    let pages = [songs("needle", 0, 20), songs("needle", 20, 20)].concat();
    assert_eq!(pages, songs("needle", 0, 100));
    assert_eq!(pages.iter().collect::<HashSet<_>>().len(), 35);
    assert!(songs("needle", 35, 20).is_empty());
    assert_eq!(f.lib.search_albums("needle", 30, 100).len(), 5);
    assert_eq!(f.lib.search_artists("artist", 60, 100).len(), 10);

    // everything, in the order of the index
    let all: Vec<String> = f.lib.tracks().into_iter().map(|t| t.id).collect();
    assert_eq!(songs("", 0, 100), all);
    assert_eq!(songs(" ", 40, 100), all[40..]);
    assert!(songs("", 70, 100).is_empty() && songs("", 0, 0).is_empty());
    assert_eq!(f.lib.search_albums("", 69, 100).len(), 1);
    assert_eq!(f.lib.search_artists("", 69, 100).len(), 1);
}
