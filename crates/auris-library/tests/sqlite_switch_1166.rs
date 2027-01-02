//! The library moves from sled to SQLite at the first start that finds it on sled.
//! What a conversion can meet is tested in `auris-store`.

use std::path::{Path, PathBuf};

use auris_core::{FavKind, PinKind, ShareKind};
use auris_library::Library;

#[allow(dead_code)] // failed scans
mod common;
use common::{back_on_sled, open, scan, tmp, write_mp3};

struct Folder(PathBuf);

impl Drop for Folder {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn music(root: &Path, files: usize) {
    for n in 0..files {
        let path = root.join(format!("music/Album {}/{n}.mp3", n % 3));
        let album = format!("Album {}", n % 3);
        let cover = [n as u8 % 3; 2000];
        write_mp3(
            &path,
            &format!("Artist {}", n % 2),
            &album,
            &format!("Song {n}"),
            Some(&cover),
        );
    }
}

/// Everything a page of the UI can ask.
fn answers(lib: &Library) -> serde_json::Value {
    let mut tracks = lib.tracks();
    tracks.sort_by(|a, b| a.uri.cmp(&b.uri));
    let mut albums = lib.albums();
    albums.sort_by(|a, b| a.id.cmp(&b.id));
    let mut artists = lib.artists();
    artists.sort_by(|a, b| a.id.cmp(&b.id));
    let covers: Vec<_> = tracks.iter().map(|t| lib.cover(&t.id)).collect();
    assert!(covers.iter().all(Option::is_some));
    serde_json::json!({
        "tracks": tracks,
        "albums": albums,
        "artists": artists,
        "covers": covers,
        "favorites": [
            serde_json::to_value(lib.favorite_tracks()).unwrap(),
            serde_json::to_value(lib.favorite_albums()).unwrap(),
            serde_json::to_value(lib.favorite_artists()).unwrap(),
        ],
        "pins": lib.pinned_albums(),
        "playlists": lib.playlists(),
        "playlist": lib.playlist(&lib.playlists()[0].id),
        "history": lib.history_tracks(50),
        "skips": lib.skips(50),
        "ratings": lib.ratings(),
        "shares": lib.shares(),
    })
}

fn names(dir: &Path) -> Vec<String> {
    let entries = std::fs::read_dir(dir).unwrap().flatten();
    let mut names: Vec<_> = entries
        .map(|e| e.file_name().into_string().unwrap())
        .collect();
    names.sort();
    names
}

#[test]
fn the_library_is_the_same_on_sqlite() {
    let root = Folder(tmp("switch"));
    music(&root.0, 9);
    let lib = open(&root.0);
    scan(&lib);
    let track = lib.tracks()[0].id.clone();
    let album = lib.albums()[0].id.clone();
    lib.toggle_favorite(FavKind::Track, &track).unwrap();
    lib.toggle_favorite(FavKind::Album, &album).unwrap();
    lib.toggle_favorite(FavKind::Artist, &lib.artists()[0].id)
        .unwrap();
    lib.toggle_pin(PinKind::Album, &album).unwrap();
    let all = lib.tracks().into_iter().map(|t| t.id).collect();
    lib.create_playlist("Mine", all).unwrap();
    lib.record_plays(&[(&track, Some(5)), (&track, Some(9))])
        .unwrap();
    lib.record_skip(&track).unwrap();
    lib.set_rating(&track, 4).unwrap();
    lib.create_share(ShareKind::Album, &album, "Shared", None)
        .unwrap();
    let wanted = answers(&lib);
    drop(lib);
    let data = root.0.join("db");
    // a new library has nothing of sled
    assert_eq!(
        names(&data),
        ["library-covers", "library.lock", "library.sqlite"]
    );

    back_on_sled(&root.0);
    assert_eq!(names(&data), ["library", "library-covers"]);
    let lib = open(&root.0);
    assert_eq!(answers(&lib), wanted);
    assert_eq!(
        names(&data)[..4],
        [
            "library",
            "library-covers",
            "library.lock",
            "library.sqlite"
        ]
    );
    let sources = lib.sources();
    let second = Library::open(&data, sources).err().unwrap().to_string();
    assert!(second.contains("another Auris has"), "{second}");
    // a scan finds nothing new, and a change stays
    scan(&lib);
    assert_eq!(answers(&lib), wanted);
    lib.set_rating(&track, 5).unwrap();
    drop(lib);
    assert_eq!(open(&root.0).ratings()[&track], 5);
}

#[test]
fn a_reset_ends_the_scan_and_leaves_nothing() {
    let root = Folder(tmp("switch-reset"));
    music(&root.0, 300);
    let lib = open(&root.0);
    scan(&lib);
    drop(lib);

    back_on_sled(&root.0);
    let lib = open(&root.0);
    lib.scan_source("s").unwrap();
    lib.reset().unwrap();
    for _ in 0..1200 {
        if !lib.scan_status().running {
            break;
        }
        std::thread::sleep(std::time::Duration::from_millis(25));
    }
    let st = lib.scan_status();
    assert!(!st.running);
    assert!(st.last_error.unwrap().contains("reset"));
    assert_eq!(lib.track_count(), 0);
    let data = root.0.join("db");
    assert!(!data.join("library").exists() && !data.join("library-covers").exists());
    drop(lib);
    let lib = open(&root.0);
    assert_eq!((lib.track_count(), lib.albums().len()), (0, 0));
    // the sources are still there: a new scan starts from nothing
    scan(&lib);
    assert_eq!(lib.track_count(), 300);
}
