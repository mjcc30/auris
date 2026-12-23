//! The tracks of a source whose folder is missing stay in the library (#1003).

use auris_library::Library;

mod common;
use common::{open, scan, tmp, write_mp3};

fn ids(lib: &Library) -> Vec<String> {
    let mut ids: Vec<_> = lib.tracks().into_iter().map(|t| t.id).collect();
    ids.sort();
    ids
}

#[test]
fn a_scan_without_the_folder_keeps_the_tracks_1003() {
    let root = tmp("missing-folder");
    let (music, away) = (root.join("music"), root.join("away"));
    for t in 0..3 {
        let path = music.join(format!("t{t}.mp3"));
        write_mp3(&path, "Alpha", "Album", &format!("Track {t}"), None);
    }
    let lib = open(&root);
    scan(&lib);
    let before = ids(&lib);
    assert_eq!(before.len(), 3);
    drop(lib);

    // the disk is not there when Auris starts
    std::fs::rename(&music, &away).unwrap();
    let lib = open(&root);
    scan(&lib);
    assert_eq!(ids(&lib), before);
    assert_eq!(lib.albums().len(), 1);

    // a mount point without its disk
    std::fs::create_dir(&music).unwrap();
    scan(&lib);
    assert_eq!(ids(&lib), before);

    // the disk is back: same tracks, same ids
    std::fs::remove_dir(&music).unwrap();
    std::fs::rename(&away, &music).unwrap();
    scan(&lib);
    assert_eq!(ids(&lib), before);
    let _ = std::fs::remove_dir_all(&root);
}
