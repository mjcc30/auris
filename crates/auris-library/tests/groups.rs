//! Every indexed track has its album and its artist, however it entered the
//! library, and no album is left without tracks (#939).

use std::path::Path;

use auris_core::{FavKind, Track};
use auris_library::Library;

mod common;
use common::{open, scan, tmp, write_mp3};

fn album(root: &Path, dir: &str, artist: &str, title: &str, tracks: u32) {
    for n in 0..tracks {
        let path = root.join(format!("music/{dir}/{n}.mp3"));
        write_mp3(&path, artist, title, &format!("{title} {n}"), None);
    }
}

/// What playing or queueing a file that no scan has read puts in the index.
fn play(lib: &Library, path: &str) {
    let mut t = Track::new(format!("src://s/{path}"), "s".into());
    t.finalize_keys();
    lib.upsert_track(&t).unwrap();
}

/// Title and number of tracks of each album, name and albums of each artist.
type Entries = (Vec<(String, usize)>, Vec<(String, usize)>);

fn entries(lib: &Library) -> Entries {
    let albums = lib.albums().into_iter().map(|a| (a.title, a.track_count));
    let artists = lib.artists().into_iter().map(|a| (a.name, a.album_count));
    (albums.collect(), artists.collect())
}

fn expected(albums: &[(&str, usize)], artists: &[(&str, usize)]) -> Entries {
    let owned = |l: &[(&str, usize)]| l.iter().map(|(n, c)| (n.to_string(), *c)).collect();
    (owned(albums), owned(artists))
}

/// The list, the pages, the songs and the statistics tell the same story.
fn assert_consistent(lib: &Library) {
    let (albums, tracks) = (lib.albums(), lib.tracks());
    for a in &albums {
        let (_, on_page) = lib.album(&a.id).unwrap();
        assert_eq!(on_page.len(), a.track_count, "{}", a.title);
        let secs: f64 = on_page.iter().filter_map(|t| t.duration_secs).sum();
        assert!((a.duration_secs - secs).abs() < 0.001, "{}", a.title);
    }
    for t in &tracks {
        assert!(lib.album_id_of(t, &Default::default()).is_some(), "{t:?}");
        assert!(lib.artist_id_by_name(&t.album_artist).is_some(), "{t:?}");
    }
    let stats = lib.stats();
    assert_eq!(stats.albums, albums.len());
    assert_eq!(stats.artists, lib.artists().len());
}

fn wait_for(lib: &Library, want: &Entries) {
    for _ in 0..200 {
        lib.invalidate();
        if entries(lib) == *want {
            return;
        }
        std::thread::sleep(std::time::Duration::from_millis(25));
    }
    assert_eq!(entries(lib), *want);
}

#[test]
fn a_track_played_before_the_scan_gets_its_album_939() {
    let root = tmp("played");
    album(&root, "one", "Alpha", "One", 3);
    album(&root, "two", "Beta", "Two", 2);
    let lib = open(&root);
    // one track of an album, and a whole one
    for path in ["one/0.mp3", "two/0.mp3", "two/1.mp3"] {
        play(&lib, path);
    }
    let want = expected(&[("One", 3), ("Two", 2)], &[("Alpha", 1), ("Beta", 1)]);
    for _ in 0..2 {
        scan(&lib);
        assert_eq!(entries(&lib), want);
        assert_consistent(&lib);
    }
    drop(lib);
    let _ = std::fs::remove_dir_all(&root);
}

#[test]
fn a_changed_tag_moves_the_track_to_its_new_album_939() {
    let root = tmp("retagged");
    album(&root, "one", "Alpha", "One", 3);
    album(&root, "two", "Beta", "Two", 2);
    let lib = open(&root);
    scan(&lib);
    let one = lib.albums()[0].id.clone();
    lib.toggle_favorite(FavKind::Album, &one).unwrap();

    // a whole album and its artist, and one track of another album
    album(&root, "two", "Gamma", "Three", 2);
    write_mp3(
        &root.join("music/one/0.mp3"),
        "Gamma",
        "Three",
        "Three 2",
        None,
    );
    scan(&lib);
    let want = expected(&[("One", 2), ("Three", 3)], &[("Alpha", 1), ("Gamma", 1)]);
    assert_eq!(entries(&lib), want);
    assert_consistent(&lib);
    assert_eq!(lib.favorite_albums()[0].id, one);
    drop(lib);
    let _ = std::fs::remove_dir_all(&root);
}

/// A library that lacks albums is repaired when it opens: no scan, which can
/// take hours on a NAS.
#[test]
fn an_existing_library_is_repaired_without_a_scan_939() {
    let root = tmp("existing");
    album(&root, "one", "Alpha", "One", 2);
    let lib = open(&root);
    scan(&lib);
    let one = lib.albums()[0].id.clone();
    let mut t = Track::new("src://s/gone.mp3".into(), "s".into());
    t.album = "Lost".into();
    t.album_artist = "Alpha".into();
    t.finalize_keys();
    lib.upsert_track(&t).unwrap();
    assert_eq!(entries(&lib), expected(&[("One", 2)], &[("Alpha", 1)]));
    drop(lib);

    let lib = open(&root);
    wait_for(&lib, &expected(&[("Lost", 1), ("One", 2)], &[("Alpha", 2)]));
    assert_consistent(&lib);
    assert_eq!(lib.albums()[1].id, one);
    drop(lib);
    let _ = std::fs::remove_dir_all(&root);
}

#[test]
fn a_purged_source_leaves_no_empty_album_939() {
    let root = tmp("purged");
    album(&root, "one", "Alpha", "One", 2);
    let lib = open(&root);
    scan(&lib);
    assert_eq!(lib.purge_source("s").unwrap(), 2);
    assert_eq!(entries(&lib), expected(&[], &[]));
    drop(lib);
    let _ = std::fs::remove_dir_all(&root);
}
