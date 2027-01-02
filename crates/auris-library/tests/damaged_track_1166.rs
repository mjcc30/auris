//! A record that cannot be read (a changed bit, or a value of a newer Auris):
//! whatever writes the track again, what the user has on it still finds it.

use std::path::{Path, PathBuf};

use auris_core::{FavKind, Track};
use auris_library::{Library, UserBackup};

#[allow(dead_code)] // pictures, failed scans
mod common;
use common::{open, scan, tmp, write_mp3};

const URI: &str = "src://s/1.mp3";

struct Folder(PathBuf);

impl Drop for Folder {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

/// A library with one scanned file, and the id of its track.
fn scanned() -> (Folder, Library, String) {
    let root = Folder(tmp("damaged"));
    write_mp3(&root.0.join("music/1.mp3"), "Artist", "Album", "Song", None);
    let lib = open(&root.0);
    scan(&lib);
    let id = lib.get_by_uri(URI).unwrap().id;
    (root, lib, id)
}

fn damage(root: &Path, id: &str) {
    let index = root.join("db").join("library");
    // the library that had it may still be closing
    let db = (0..100).find_map(|_| {
        let db = sled::open(&index).ok();
        if db.is_none() {
            std::thread::sleep(std::time::Duration::from_millis(50));
        }
        db
    });
    let db = db.unwrap();
    let tracks = db.open_tree("tracks").unwrap();
    assert!(tracks.insert(id, b"{").unwrap().is_some());
    db.flush().unwrap();
}

/// These tests write in the files of sled, between two starts.
fn on_sqlite() -> bool {
    std::env::var("AURIS_LIBRARY_STORE").is_ok_and(|store| store == "sqlite")
}

/// The favorite and the playlist of the track, after `write` on a library whose
/// record of it is damaged.
fn keeps_what_the_user_has(write: impl FnOnce(&Library)) {
    if on_sqlite() {
        return;
    }
    let (root, lib, id) = scanned();
    lib.toggle_favorite(FavKind::Track, &id).unwrap();
    let list = lib
        .create_playlist("Mine", vec![id.clone()])
        .unwrap()
        .id
        .clone();
    drop(lib);
    damage(&root.0, &id);

    let lib = open(&root.0);
    assert!(lib.track(&id).is_none() && lib.get_by_uri(URI).is_none());
    write(&lib);
    assert_eq!(lib.get_by_uri(URI).unwrap().id, id);
    assert_eq!(lib.favorite_tracks().len(), 1);
    assert_eq!(lib.playlist(&list).unwrap().1.len(), 1);
    assert_eq!(lib.track_count(), 1);
}

#[test]
fn a_rescan_repairs_the_track_in_place() {
    keeps_what_the_user_has(|lib| {
        scan(lib);
        assert_eq!(lib.albums()[0].track_count, 1);
    });
}

/// Left there, it would stop every regrouping of the albums.
#[test]
fn a_removed_source_takes_its_damaged_track_with_it() {
    if on_sqlite() {
        return;
    }
    let (root, lib, id) = scanned();
    drop(lib);
    damage(&root.0, &id);
    let lib = open(&root.0);
    assert_eq!(lib.purge_source("s").unwrap(), 1);
    assert_eq!((lib.albums().len(), lib.artists().len()), (0, 0));
}

#[test]
fn a_play_repairs_the_track_in_place() {
    keeps_what_the_user_has(|lib| {
        let mut played = [Track::new(URI.into(), "s".into())];
        lib.upsert_tracks(&mut played).unwrap();
    });
}

/// The backup of another install has another id for the same file.
#[test]
fn a_restore_leaves_the_track_to_the_next_scan() {
    let (_root, other, its_id) = scanned();
    other.toggle_favorite(FavKind::Track, &its_id).unwrap();
    let files = other.user_backup().unwrap().into_iter();
    let files: Vec<_> = files.map(|(name, data)| (name.into(), data)).collect();
    keeps_what_the_user_has(|lib| {
        let backup = UserBackup::read(&files).unwrap();
        lib.restore_user_data(backup).unwrap();
        scan(lib);
    });
}
