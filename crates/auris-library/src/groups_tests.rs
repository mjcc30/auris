//! Entries of an index made by hand: older keys, stale names, a full disk.

use std::path::PathBuf;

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
    // those of the first track
    assert_eq!((a.year, a.label.as_deref()), (None, Some("New")));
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
