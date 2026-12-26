//! Changes sent together (#1086): apps send one request per selected song, and
//! none of them may be lost.

use std::collections::HashSet;
use std::sync::Barrier;

use auris_core::{FavKind, PinKind};
use auris_library::Library;

#[allow(dead_code)] // nothing to scan here
mod common;
use common::{open, tmp};

const THREADS: usize = 8;
const EACH: usize = 25;
const ALL: usize = THREADS * EACH;

/// Calls `change` with 0 to `ALL`, from `THREADS` threads that start together.
fn together(change: impl Fn(usize) + Sync) {
    let start = Barrier::new(THREADS);
    std::thread::scope(|scope| {
        for thread in 0..THREADS {
            let (start, change) = (&start, &change);
            scope.spawn(move || {
                start.wait();
                (0..EACH).for_each(|n| change(thread * EACH + n));
            });
        }
    });
}

fn with_library(tag: &str, test: impl FnOnce(&Library)) {
    let root = tmp(tag);
    std::fs::create_dir_all(root.join("music")).unwrap();
    let lib = open(&root);
    test(&lib);
    drop(lib);
    let _ = std::fs::remove_dir_all(&root);
}

fn distinct(ids: &[String]) -> usize {
    ids.iter().collect::<HashSet<_>>().len()
}

#[test]
fn favorites_changed_together_are_all_kept() {
    with_library("par-favs", |lib| {
        let toggle = |n: usize| {
            let kind = [FavKind::Track, FavKind::Album, FavKind::Artist][n % 3];
            lib.toggle_favorite(kind, &format!("id{n}")).unwrap();
        };
        together(toggle);
        let f = lib.favorites();
        let kept = [&f.tracks, &f.albums, &f.artists].map(|ids| distinct(ids));
        assert_eq!(kept.iter().sum::<usize>(), ALL);
        together(toggle);
        let f = lib.favorites();
        assert!(f.tracks.is_empty() && f.albums.is_empty() && f.artists.is_empty());
    });
}

#[test]
fn pins_changed_together_are_all_kept() {
    with_library("par-pins", |lib| {
        together(|n| {
            let kind = [PinKind::Album, PinKind::Playlist, PinKind::Radio][n % 3];
            lib.toggle_pin(kind, &format!("id{n}")).unwrap();
        });
        let p = lib.pins();
        let kept = [&p.albums, &p.playlists, &p.radios].map(|ids| distinct(ids));
        assert_eq!(kept.iter().sum::<usize>(), ALL);
    });
}

/// Songs added while the playlist is renamed: neither undoes the other.
#[test]
fn a_playlist_changed_together_keeps_everything() {
    with_library("par-list", |lib| {
        let id = lib.create_playlist("Mix", vec![]).unwrap().id;
        together(|n| {
            if n % 5 == 0 {
                lib.update_playlist(&id, Some("New"), None, None).unwrap();
            } else {
                lib.add_to_playlist(&id, vec![format!("id{n}")]).unwrap();
            }
        });
        let p = lib.playlist(&id).unwrap().0;
        assert_eq!(
            (p.name.as_str(), distinct(&p.track_ids)),
            ("New", ALL / 5 * 4)
        );
    });
}

/// A change that read the playlist before its removal must not write it again.
#[test]
fn a_deleted_playlist_does_not_come_back() {
    with_library("par-delete", |lib| {
        for _ in 0..ALL {
            let id = lib.create_playlist("Mix", vec![]).unwrap().id;
            let start = Barrier::new(2);
            std::thread::scope(|scope| {
                scope.spawn(|| {
                    start.wait();
                    for _ in 0..4 {
                        lib.update_playlist(&id, Some("New"), None, None).unwrap();
                    }
                });
                start.wait();
                assert!(lib.delete_playlist(&id).unwrap());
            });
            assert!(lib.playlist(&id).is_none());
        }
    });
}

#[test]
fn skips_recorded_together_are_all_kept() {
    with_library("par-skips", |lib| {
        together(|n| lib.record_skip(&format!("id{n}")).unwrap());
        assert_eq!(lib.skip_counts().len(), ALL);
    });
}
