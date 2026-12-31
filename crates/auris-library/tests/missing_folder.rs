//! The tracks of a source whose folder is missing stay in the library (#1003).

use auris_library::Library;

mod common;
use common::{open, scan, tmp, try_scan, write_mp3};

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
    let st = try_scan(&lib);
    let why = st.last_error.unwrap_or_default();
    assert!(st.errors == 1 && why.contains("introuvable"), "{why}");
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

/// `lost+found` at the top of a disk, for example: said in the log only.
#[cfg(unix)]
#[test]
fn a_refused_sub_folder_is_no_scan_error_1011() {
    use std::os::unix::fs::PermissionsExt;
    let root = tmp("refused-folder");
    let (music, refused) = (root.join("music"), root.join("music/lost+found"));
    write_mp3(&music.join("t.mp3"), "Alpha", "Album", "Track", None);
    std::fs::create_dir(&refused).unwrap();
    let mode = |mode| std::fs::set_permissions(&refused, PermissionsExt::from_mode(mode));
    mode(0o000).unwrap();
    // root reads it all the same
    if std::fs::read_dir(&refused).is_err() {
        let lib = open(&root);
        scan(&lib);
        assert_eq!(lib.tracks().len(), 1);
    }
    mode(0o755).unwrap();
    let _ = std::fs::remove_dir_all(&root);
}

/// A share that hangs in the middle of a scan: an album is listed no more, and
/// a file of another one is there but cannot be read (#1011).
#[test]
fn a_scan_of_half_an_answer_keeps_the_tracks_1011() {
    let root = tmp("half-answer");
    let music = root.join("music");
    for album in ["One", "Two"] {
        for t in 0..2 {
            let path = music.join(album).join(format!("t{t}.mp3"));
            write_mp3(&path, "Alpha", album, &format!("Track {t}"), None);
        }
    }
    let lib = open(&root);
    scan(&lib);
    let before = lib.tracks();
    assert_eq!((before.len(), lib.albums().len()), (4, 2));

    std::fs::remove_dir_all(music.join("One")).unwrap();
    std::fs::write(music.join("Two/t0.mp3"), b"").unwrap();
    assert_eq!(try_scan(&lib).errors, 1);
    let titles = |tracks: Vec<auris_core::Track>| -> Vec<_> {
        let of = |t: auris_core::Track| (t.id, t.title, t.album);
        tracks.into_iter().map(of).collect()
    };
    assert_eq!(titles(lib.tracks()), titles(before));
    let albums = lib.albums();
    assert!(albums.iter().all(|a| a.track_count == 2), "{albums:?}");
    assert_eq!(albums.len(), 2);
    let _ = std::fs::remove_dir_all(&root);
}
