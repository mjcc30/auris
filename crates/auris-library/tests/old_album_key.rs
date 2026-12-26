//! An index written by v0.8.0 and not scanned since (#943): its tracks have the
//! album key of that version, the lowercase title as it is written in the tags.

use std::cell::OnceCell;
use std::path::PathBuf;
use std::sync::Arc;

use auris_core::Track;
use auris_library::Library;
use auris_sources::SourcesManager;

struct Fixture {
    root: PathBuf,
    lib: Library,
}

impl Drop for Fixture {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.root);
    }
}

/// Title, disc and number of the tracks of the index.
const TRACKS: [(&str, u32, u32); 9] = [
    ("One (Deluxe Edition)", 1, 1),
    ("One (Deluxe Edition)", 1, 2),
    ("Two [Remastered]", 1, 1),
    ("Live, Disc 2", 2, 1),
    ("Live, Disc 10", 10, 1),
    ("Live, Disc 1", 1, 2),
    ("Live, Disc 1", 1, 1),
    ("Don’t  Stop", 1, 1),
    ("Plain", 1, 1),
];

fn track(n: usize, old_key: bool) -> Track {
    let (album, disc, number) = TRACKS[n];
    let mut t = Track::new(format!("src://s/{n}.flac"), "s".into());
    t.id = n.to_string();
    t.title = format!("{album} {number}");
    t.album = album.into();
    t.artist = "Alpha".into();
    t.album_artist = "Alpha".into();
    t.disc_number = Some(disc);
    t.track_number = Some(number);
    t.added_at = 1_000 + n as i64;
    t.finalize_keys();
    if old_key {
        t.album_key = format!("alpha|{}", album.to_lowercase());
    }
    t
}

fn index(old_key: impl Fn(usize) -> bool) -> Fixture {
    let root = std::env::temp_dir().join(format!("auris-943-{}", uuid::Uuid::new_v4()));
    let sources = Arc::new(SourcesManager::new(Vec::new()).unwrap());
    let lib = Library::open(&root, sources).unwrap();
    for n in 0..TRACKS.len() {
        lib.upsert_track(&track(n, old_key(n))).unwrap();
    }
    // no track of this source: only makes the entries, as a start does
    assert_eq!(lib.purge_source("none").unwrap(), 0);
    Fixture { root, lib }
}

impl Fixture {
    /// Ids of the tracks shown by the album with this title.
    fn shown(&self, title: &str) -> Vec<String> {
        let mut albums = self.lib.albums();
        albums.retain(|a| a.title == title);
        assert_eq!(albums.len(), 1, "{title}");
        let (_, tracks) = self.lib.album(&albums[0].id).unwrap();
        tracks.into_iter().map(|t| t.id).collect()
    }
}

#[test]
fn an_album_shows_its_tracks_943() {
    let f = index(|_| true);
    assert_eq!(f.lib.albums().len(), 7);
    for (title, want) in [
        ("One (Deluxe Edition)", &["0", "1"][..]),
        ("Two [Remastered]", &["2"]),
        ("Don’t  Stop", &["7"]),
        ("Plain", &["8"]),
        // one album since #559, three entries until a scan: in disc order
        ("Live, Disc 1", &["6", "5", "3", "4"]),
        ("Live, Disc 2", &["6", "5", "3", "4"]),
        ("Live, Disc 10", &["6", "5", "3", "4"]),
    ] {
        assert_eq!(f.shown(title), want, "{title}");
    }
}

#[test]
fn a_track_leads_to_an_album_that_has_it_943() {
    // the second one: tracks that a scan stopped too early did not reach
    for f in [index(|_| true), index(|n| n % 2 == 0)] {
        let by_title = OnceCell::new();
        for old_key in [true, false] {
            for (n, (title, ..)) in TRACKS.iter().enumerate() {
                // a track of the queue can have another key than the index
                let id = f.lib.album_id_of(&track(n, old_key), &by_title);
                let (_, tracks) = f.lib.album(&id.expect(title)).unwrap();
                assert!(tracks.iter().any(|t| t.id == n.to_string()), "{n}");
            }
        }
    }
}

/// The other views show the picture of the album for it (#1096).
#[test]
fn a_track_without_picture_has_the_one_of_its_album_1096() {
    let f = index(|_| true);
    f.lib.put_cover("0", b"picture").unwrap();
    f.lib
        .upsert_track(&Track {
            has_cover: true,
            ..track(0, true)
        })
        .unwrap();
    // makes the entries again, with the picture
    f.lib.purge_source("none").unwrap();
    // the queue can hold another key than the index
    for old_key in [true, false] {
        let part = f.lib.cover_part(&track(1, old_key), 0, 100);
        assert_eq!(part.expect("a picture").bytes, b"picture", "{old_key}");
    }
}

#[test]
fn a_queued_track_finds_its_album_after_the_scan_943() {
    let f = index(|_| false);
    for (n, (title, ..)) in TRACKS.iter().enumerate() {
        let id = |old_key| f.lib.album_id_of(&track(n, old_key), &OnceCell::new());
        assert!(id(false).is_some());
        assert_eq!(id(true), id(false), "{title}");
    }
}

#[test]
fn an_album_has_the_date_of_its_first_track_943() {
    let f = index(|_| true);
    let facts = f.lib.album_facts();
    assert_eq!(facts.len(), 5);
    for (title, want) in [
        ("One (Deluxe Edition)", 1_000),
        ("Two [Remastered]", 1_002),
        ("Live, Disc 1", 1_003),
        ("Live, Disc 2", 1_003),
        ("Don’t  Stop", 1_007),
        ("Plain", 1_008),
    ] {
        let facts = &facts[&Track::album_key_for("Alpha", title)];
        assert_eq!(facts.added_at, want, "{title}");
    }
}

#[test]
fn a_search_in_a_source_finds_the_albums_943() {
    let f = index(|_| true);
    let found = |source| f.lib.search_grouped("", source).albums.total;
    assert_eq!(found(None), 7);
    assert_eq!(found(Some("s")), 7);
    assert_eq!(found(Some("other")), 0);
}
