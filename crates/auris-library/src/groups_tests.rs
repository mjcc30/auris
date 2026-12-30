//! Entries of an index made by hand: older keys, stale names, a full disk.

use std::path::PathBuf;

use auris_core::{FavKind, PinKind, ShareKind};
use auris_sources::SourcesManager;

use super::*;
use crate::Library;

/// Freed at the end of the test.
struct Fixture {
    root: PathBuf,
    lib: Library,
}

impl Drop for Fixture {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.root);
    }
}

fn fixture() -> Fixture {
    let root = std::env::temp_dir().join(format!("auris-groups-{}", uuid::Uuid::new_v4()));
    let sources = Arc::new(SourcesManager::new(Vec::new()).unwrap());
    let lib = Library::open(&root, sources).unwrap();
    Fixture { root, lib }
}

impl Fixture {
    fn track(&self, id: &str, album: &str, edit: impl Fn(&mut Track)) {
        let mut t = Track::new(format!("src://s/{id}.mp3"), "s".into());
        t.id = id.into();
        t.album = album.into();
        t.album_artist = "Alpha".into();
        t.duration_secs = Some(60.0);
        t.finalize_keys();
        edit(&mut t);
        self.lib.upsert_track(&t).unwrap();
    }

    /// An album entry as a scan of an older Auris left it.
    fn entry(&self, key: &str, id: &str, title: &str) {
        let a = Album {
            id: id.into(),
            title: title.into(),
            artist: "Alpha".into(),
            year: None,
            cover_track_id: Some("gone".into()),
            track_count: 9,
            duration_secs: 1.0,
            label: Some("Kept".into()),
            publisher: None,
            copyright: None,
        };
        let put = |tree, key: &str, value| {
            let tree = self.lib.tree(tree);
            tree.insert(key, value).unwrap();
        };
        put(TREE_ALBUMS, id, enc(&a).unwrap());
        put(TREE_ALBUM_BY_KEY, key, enc(&id).unwrap());
    }

    fn regroup(&self) -> usize {
        let changes = regroup(&self.lib.covers, 0).unwrap();
        self.lib.invalidate();
        assert_eq!(regroup(&self.lib.covers, 0).unwrap(), 0, "not stable");
        changes
    }

    fn albums(&self) -> Vec<(String, String, usize)> {
        let albums = self.lib.albums().into_iter();
        albums.map(|a| (a.id, a.title, a.track_count)).collect()
    }
}

#[test]
fn a_disk_without_room_is_not_written_939() {
    let f = fixture();
    f.track("1", "One", |_| {});
    f.track("2", "Two", |_| {});
    let err = regroup(&f.lib.covers, u64::MAX).unwrap_err();
    assert!(err.to_string().contains("free some space"), "{err}");
    assert!(f.albums().is_empty() && f.lib.artists().is_empty());

    // an entry and its key, for each album and for the artist
    assert_eq!(f.regroup(), 6);
    assert_eq!(f.albums().len(), 2);
    // nothing to write: no room needed
    assert_eq!(regroup(&f.lib.covers, u64::MAX).unwrap(), 0);
}

/// Before #559 each disc was an album. Its id is in the favorites.
#[test]
fn an_album_under_an_older_key_keeps_its_id_939() {
    let f = fixture();
    f.entry("alpha|live (cd 1)", "live-1", "Live (CD 1)");
    f.entry("alpha|live (cd 2)", "live-2", "Live (CD 2)");
    f.track("1", "Live (CD 1)", |t| t.disc_number = Some(1));
    f.track("2", "Live (CD 2)", |t| t.disc_number = Some(2));
    f.regroup();
    let want = ("live-1".to_string(), "Live (CD 1)".to_string(), 2);
    assert_eq!(f.albums(), [want]);
    assert_eq!(f.lib.stats().albums, 1);
}

/// A file added to an album since #559 made a second entry, under the new key:
/// the user's choices are on the first one.
#[test]
fn a_replaced_album_leaves_its_favorite_pin_and_link_to_the_other_939() {
    let f = fixture();
    f.entry("alpha|one (deluxe edition)", "old", "One (Deluxe Edition)");
    f.entry("alpha|one deluxe edition", "new", "One (Deluxe Edition)");
    f.entry("alpha|gone", "gone", "Gone");
    f.track("1", "One (Deluxe Edition)", |_| {});
    f.track("2", "Two", |_| {});
    for id in ["gone", "old", "other"] {
        f.lib.toggle_favorite(FavKind::Album, id).unwrap();
        f.lib.toggle_pin(PinKind::Album, id).unwrap();
    }
    f.lib.toggle_favorite(FavKind::Track, "old").unwrap();
    f.lib.set_rating("old", 4).unwrap();
    let link = |kind| f.lib.create_share(kind, "old", "x", None).unwrap().token;
    let (album, track) = (link(ShareKind::Album), link(ShareKind::Track));

    // a full disk: nothing moves
    regroup(&f.lib.covers, u64::MAX).unwrap_err();
    assert_eq!(f.lib.favorites().albums, ["gone", "old", "other"]);

    f.regroup();
    // an album without tracks has no other one to go to
    assert_eq!(f.lib.favorites().albums, ["gone", "new", "other"]);
    assert_eq!(f.lib.pins().albums, ["gone", "new", "other"]);
    assert_eq!(f.lib.favorite_albums()[0].id, "new");
    assert_eq!(f.lib.pinned_albums()[0].id, "new");
    assert_eq!(f.lib.ratings(), [("new".to_string(), 4)].into());
    assert_eq!(f.lib.share(&album).unwrap().id, "new");
    // the id of a track, even if it is the same
    assert_eq!(f.lib.favorites().tracks, ["old"]);
    assert_eq!(f.lib.share(&track).unwrap().id, "old");
}

/// The favorites and pins changed while a scan moves those of an album stay.
#[test]
fn a_repair_keeps_what_the_user_changes_meanwhile_1086() {
    const CHANGES: usize = 1000;
    let f = fixture();
    f.entry("alpha|one deluxe edition", "new", "One (Deluxe Edition)");
    f.track("1", "One (Deluxe Edition)", |_| {});
    f.lib
        .set_favorites(&[(FavKind::Album, "new")], true)
        .unwrap();
    std::thread::scope(|scope| {
        let user = scope.spawn(|| {
            for n in 0..CHANGES {
                let id = format!("id{n}");
                f.lib.toggle_favorite(FavKind::Track, &id).unwrap();
                f.lib.toggle_pin(PinKind::Radio, &id).unwrap();
            }
        });
        while !user.is_finished() {
            f.entry("alpha|one (deluxe edition)", "old", "One (Deluxe Edition)");
            f.lib
                .set_favorites(&[(FavKind::Album, "old")], true)
                .unwrap();
            f.lib.toggle_pin(PinKind::Album, "old").unwrap();
            regroup(&f.lib.covers, 0).unwrap();
        }
    });
    assert_eq!(f.lib.favorites().tracks.len(), CHANGES);
    assert_eq!(f.lib.pins().radios.len(), CHANGES);
    assert_eq!(f.lib.favorites().albums, ["new"]);
    assert_eq!(f.lib.pins().albums, ["new"]);
}

/// Discs that become one album: whichever has the favorite, it stays, once.
#[test]
fn a_favorite_on_any_disc_stays_939() {
    for favorites in [&["live-2"][..], &["live-3", "live-1", "live-2"]] {
        let f = fixture();
        for n in 1..=3 {
            let title = format!("Live (CD {n})");
            let key = format!("alpha|live (cd {n})");
            f.entry(&key, &format!("live-{n}"), &title);
            f.track(&n.to_string(), &title, |t| t.disc_number = Some(n));
        }
        for id in favorites {
            f.lib.toggle_favorite(FavKind::Album, id).unwrap();
            f.lib.toggle_pin(PinKind::Album, id).unwrap();
        }
        // the favorites, the pins, 3 albums, 4 keys, the artist and its key
        assert_eq!(f.regroup(), 11);
        assert_eq!(f.albums().len(), 1);
        assert_eq!(f.lib.favorites().albums, ["live-1"]);
        assert_eq!(f.lib.pins().albums, ["live-1"]);
        assert_eq!(f.lib.favorite_albums()[0].track_count, 3);
    }
}

/// Not scanned since #559: the tracks still have the older key.
#[test]
fn an_older_key_still_in_use_stays_939() {
    let f = fixture();
    f.entry("alpha|live (cd 1)", "live-1", "Live (CD 1)");
    f.track("1", "Live (CD 1)", |t| {
        t.album_key = "alpha|live (cd 1)".into();
    });
    f.track("2", "Live (CD 2)", |_| {});
    f.regroup();
    let ids: Vec<_> = f.albums().into_iter().map(|(id, _, n)| (id, n)).collect();
    assert_eq!(ids.len(), 2);
    assert_eq!(ids[0], ("live-1".into(), 1));
    assert_eq!((ids[1].0 != "live-1", ids[1].1), (true, 1));
}

#[test]
fn an_entry_takes_the_names_its_tracks_have_now_939() {
    let f = fixture();
    f.entry("alpha|one", "one", "ONE");
    f.track("2", "One", |t| {
        t.track_number = Some(2);
        t.year = Some(1999);
    });
    f.track("1", "One", |t| {
        t.track_number = Some(1);
        t.label = Some("New".into());
    });
    f.regroup();
    let a = f.lib.albums().remove(0);
    assert_eq!((&a.id[..], &a.title[..], a.track_count), ("one", "One", 2));
    // those of the first track, and the year of the only dated one (#1021)
    assert_eq!((a.year, a.label.as_deref()), (Some(1999), Some("New")));
    assert_eq!(a.duration_secs, 120.0);

    // still those of a track: nothing changes, whichever comes first
    f.track("0", "one", |t| t.track_number = Some(0));
    f.regroup();
    assert_eq!(f.lib.albums()[0].title, "One");

    // another year only: the entry follows it
    for id in ["0", "1", "2"] {
        f.track(id, "One", |t| t.year = Some(2001));
    }
    f.regroup();
    assert_eq!(f.lib.albums()[0].year, Some(2001));

    // an artist too
    let id = f.lib.artists()[0].id.clone();
    for n in ["0", "1", "2"] {
        f.track(n, "One", |t| t.album_artist = "ALPHA".into());
    }
    f.regroup();
    let artist = f.lib.artists().remove(0);
    assert_eq!((artist.id, &artist.name[..]), (id, "ALPHA"));
    assert_eq!(f.lib.albums()[0].artist, "ALPHA");
}

/// Year of the only album, with tracks that have `years` in this order.
fn year_with(f: &Fixture, years: &[Option<u32>]) -> Option<u32> {
    for (n, year) in years.iter().enumerate() {
        f.track(&n.to_string(), "One", |t| {
            t.track_number = Some(n as u32);
            t.year = *year;
        });
    }
    f.regroup();
    assert_eq!(f.albums().len(), 1);
    f.lib.albums()[0].year
}

#[test]
fn a_new_album_takes_the_year_of_its_dated_tracks_1021() {
    let (a, b) = (Some(1999), Some(2019));
    for (years, want) in [
        (&[None, b, b][..], b),
        // the most frequent, else the most recent, whatever the order
        (&[None, a, a, b], a),
        (&[None, b, a, a], a),
        (&[None, a, b], b),
        (&[None, b, a], b),
        (&[None, None], None),
        // the first track has one: it counts as any other (#1033)
        (&[a, None, b, b], b),
        (&[a, b, b], b),
        (&[b, b, a], b),
    ] {
        assert_eq!(year_with(&fixture(), years), want, "{years:?}");
    }
}

/// A short silent MP3 of the album "One", from `year`.
fn mp3_from(year: u32) -> Vec<u8> {
    let mut frames = Vec::new();
    for (id, value) in [(b"TALB", "One"), (b"TYER", &year.to_string())] {
        frames.extend(id);
        frames.extend((value.len() as u32 + 1).to_be_bytes());
        frames.extend([0, 0, 0]);
        frames.extend(value.as_bytes());
    }
    let mut out = b"ID3\x03\0\0\0\0\0".to_vec();
    out.push(frames.len() as u8);
    out.extend(frames);
    for _ in 0..20 {
        out.extend([0xFF, 0xFB, 0x90, 0x00]);
        out.extend([0u8; 413]);
    }
    out
}

/// A scan reads files in parallel: any of them can be the first of its album.
#[tokio::test]
async fn the_year_of_an_album_does_not_depend_on_which_file_is_read_first_1033() {
    for read in [[1999, 2019, 2019], [2019, 1999, 2019], [2019, 2019, 1999]] {
        let f = fixture();
        std::fs::create_dir_all(&f.root).unwrap();
        let music = auris_core::Source::new_local("music", f.root.to_str().unwrap());
        let id = music.id.clone();
        let sources = Arc::new(SourcesManager::new(vec![music]).unwrap());
        let scan = async |name: &str, year| {
            std::fs::write(f.root.join(name), mp3_from(year)).unwrap();
            let uri = format!("src://{id}/{name}");
            crate::index::probe_and_store(&f.lib.covers, &sources, &uri, None)
                .await
                .unwrap();
        };
        for (n, year) in read.into_iter().enumerate() {
            scan(&format!("{n}.mp3"), year).await;
        }
        f.regroup();
        assert_eq!(f.lib.albums()[0].year, Some(2019), "{read:?}");

        // an album that has a year keeps it
        for name in ["3.mp3", "4.mp3", "5.mp3"] {
            scan(name, 1999).await;
        }
        f.regroup();
        assert_eq!(f.lib.albums()[0].year, Some(2019), "{read:?}");
    }
}

#[test]
fn an_album_without_year_gets_one_and_keeps_its_id_1021() {
    let f = fixture();
    f.entry("alpha|one", "one", "One");
    let (a, b) = (Some(1999), Some(2019));
    assert_eq!(year_with(&f, &[None, None, None]), None);
    assert_eq!(year_with(&f, &[None, b, b]), b);
    // it has a year now: kept while a track has it
    assert_eq!(year_with(&f, &[None, b, a, a]), b);
    // no track has it any more
    assert_eq!(year_with(&f, &[None, a, a, a]), a);
    assert_eq!(year_with(&f, &[None; 4]), None);
    assert_eq!(f.albums()[0].0, "one");
}

/// The year comes from a track that spells the title in another way: the next
/// update must not take the entry for a stale one.
#[test]
fn a_filled_year_does_not_change_the_names_1021() {
    let f = fixture();
    f.entry("alpha|one", "one", "One");
    f.track("0", "ONE", |t| t.year = Some(2019));
    f.track("1", "One", |_| {});
    f.regroup();
    let a = f.lib.albums().remove(0);
    assert_eq!(
        (&a.id[..], &a.title[..], a.year),
        ("one", "One", Some(2019))
    );
    assert_eq!(a.label.as_deref(), Some("Kept"));
}

#[test]
fn a_cover_is_the_one_of_a_track_that_has_one_939() {
    let f = fixture();
    f.entry("alpha|one", "one", "One");
    let covers = |on: [bool; 3]| {
        for (n, has_cover) in on.into_iter().enumerate() {
            f.track(&n.to_string(), "One", |t| t.has_cover = has_cover);
        }
        f.regroup();
        let album = f.lib.albums()[0].cover_track_id.clone();
        assert_eq!(f.lib.artists()[0].cover_track_id, album);
        assert_eq!(f.lib.albums()[0].label.as_deref(), Some("Kept"));
        album
    };
    assert_eq!(covers([false, true, true]).as_deref(), Some("1"));
    assert_eq!(covers([true, true, true]).as_deref(), Some("1"), "kept");
    assert_eq!(covers([true, false, true]).as_deref(), Some("0"));
    assert_eq!(covers([false; 3]), None);
}

#[test]
fn a_record_that_cannot_be_read_is_written_again_939() {
    let f = fixture();
    f.track("1", "One", |_| {});
    f.regroup();
    let id = f.albums()[0].0.clone();
    f.lib.tree(TREE_ALBUMS).insert(&id, b"{").unwrap();
    f.regroup();
    assert_eq!(f.albums()[0].1, "One");
    f.lib.tree(TREE_ALBUMS).clear().unwrap();
    f.regroup();
    assert_eq!(f.albums()[0].1, "One");
}
