//! What a restored backup is tied to in another library (#1165): records that
//! share an address, a source that does not answer, the copies chosen for
//! Spotify tracks, and what the user is told.

use std::path::{Path, PathBuf};
use std::sync::Arc;

use auris_core::{FavKind, Source, Track};
use auris_library::{Library, Restored, ScanStatus, UserBackup};
use auris_sources::{SourcesManager, spotify_match};

#[allow(dead_code)] // several sources here
mod common;
use common::{tmp, write_mp3};

const RADIO: &str = "http://radio.test/live";
const SPOTIFY: &str = "spotify:track:4cOdK2wGLETKBW3PvgPWqT";

type Files = Vec<(String, Vec<u8>)>;

/// A library whose sources are folders of `root`, with their names as ids.
struct Install {
    root: PathBuf,
    sources: Arc<SourcesManager>,
    lib: Library,
}

impl Install {
    fn new(folders: &[&str]) -> Self {
        let root = tmp("links");
        let source = |id: &&str| {
            std::fs::create_dir_all(root.join(id)).unwrap();
            let folder = Source::new_local(id, root.join(id).to_str().unwrap());
            Source {
                id: id.to_string(),
                ..folder
            }
        };
        let sources = Arc::new(SourcesManager::new(folders.iter().map(source).collect()).unwrap());
        let lib = Library::open(&root.join("db"), sources.clone()).unwrap();
        Install { root, sources, lib }
    }

    fn song(&self, path: &str) {
        write_mp3(&self.root.join(path), "Artist", "Album", "Song", None);
    }

    fn scan(&self) -> ScanStatus {
        self.lib.scan_all().unwrap();
        self.scanned()
    }

    fn scanned(&self) -> ScanStatus {
        for _ in 0..1200 {
            let st = self.lib.scan_status();
            if !st.running {
                return st;
            }
            std::thread::sleep(std::time::Duration::from_millis(25));
        }
        panic!("scan still running");
    }

    fn id(&self, uri: &str) -> String {
        self.lib.get_by_uri(uri).unwrap().id
    }

    fn backup(&self) -> Files {
        let files = self.lib.user_backup().unwrap().into_iter();
        files.map(|(name, data)| (name.into(), data)).collect()
    }

    fn restore(&self, files: &Files) -> Restored {
        let backup = UserBackup::read(files).unwrap();
        self.lib.restore_user_data(backup).unwrap()
    }

    /// Addresses of the favorite tracks, then number of tracks in the library.
    fn favorites(&self) -> (Vec<String>, usize) {
        let uris = self.lib.favorite_tracks().into_iter().map(|t| t.uri);
        self.lib.invalidate();
        (uris.collect(), self.lib.track_count())
    }

    fn chosen(&self) -> String {
        let files = self.backup();
        let (_, choices) = files.iter().find(|f| f.0.contains("match")).unwrap();
        let choices: serde_json::Value = serde_json::from_slice(choices).unwrap();
        choices[SPOTIFY].as_str().unwrap().into()
    }
}

impl Drop for Install {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.root);
    }
}

fn not_found(done: &Restored) -> usize {
    done.entries.values().map(|e| e.not_found).sum()
}

/// A backup where the addresses lose what follows `?`.
fn same_address(files: Files) -> Files {
    use flate2::{Compression, read::GzDecoder, write::GzEncoder};
    use std::io::{Read, Write};
    let cut = |(name, data): (String, Vec<u8>)| {
        if name != "data/records.json.gz" {
            return (name, data);
        }
        let mut text = String::new();
        GzDecoder::new(&data[..]).read_to_string(&mut text).unwrap();
        for day in DAYS {
            text = text.replace(&format!("?{day}"), "");
        }
        let mut gz = GzEncoder::new(Vec::new(), Compression::fast());
        gz.write_all(text.as_bytes()).unwrap();
        (name, gz.finish().unwrap())
    };
    files.into_iter().map(cut).collect()
}

const DAYS: [&str; 3] = ["Monday", "Friday", "Sunday"];

/// Before #1166 a radio got a new record each time it was played.
#[test]
fn records_that_share_an_address_become_one() {
    for uri in [RADIO, "src://music/1.mp3"] {
        let a = Install::new(&["music"]);
        for day in DAYS {
            let mut t = Track::new(format!("{uri}?{day}"), "http".into());
            t.title = "Song".into();
            t.finalize_keys();
            a.lib.upsert_track(&t).unwrap();
            a.lib.create_playlist(day, vec![t.id.clone()]).unwrap();
            a.lib.toggle_favorite(FavKind::Track, &t.id).unwrap();
        }
        let b = Install::new(&["music"]);
        let done = b.restore(&same_address(a.backup()));
        let songs = || -> Vec<usize> {
            let ids = b.lib.playlists().into_iter().map(|p| p.id);
            ids.map(|id| b.lib.playlist(&id).unwrap().1.len()).collect()
        };
        assert_eq!(songs(), [1, 1, 1], "{uri}");
        assert_eq!(not_found(&done), 0, "{uri}");
        assert_eq!(b.favorites(), (vec![uri.to_string()], 1));
        b.song("music/1.mp3");
        assert_eq!(b.scan().errors, 0);
        assert_eq!(songs(), [1, 1, 1], "{uri}, scanned");
        assert_eq!(b.favorites().0, [uri]);
    }
}

/// A file whose artist tag is there and empty: the key of its artist is empty.
#[test]
fn an_artist_without_a_name_is_restored() {
    let song = |i: &Install| write_mp3(&i.root.join("music/1.mp3"), "", "Album", "Song", None);
    let a = Install::new(&["music"]);
    song(&a);
    assert_eq!(a.scan().errors, 0);
    let artist = a.lib.artists()[0].clone();
    assert_eq!(artist.name, "");
    let track = a.id("src://music/1.mp3");
    a.lib.toggle_favorite(FavKind::Artist, &artist.id).unwrap();
    a.lib.toggle_favorite(FavKind::Track, &track).unwrap();
    let backup = a.backup();
    assert_eq!(not_found(&a.restore(&backup)), 0, "where it was made");

    let b = Install::new(&["music"]);
    assert_eq!(not_found(&b.restore(&backup)), 0);
    song(&b);
    assert_eq!(b.scan().errors, 0);
    for i in [&a, &b] {
        assert_eq!(i.favorites(), (vec!["src://music/1.mp3".into()], 1));
        assert_eq!(i.lib.favorite_artists().len(), 1);
        assert_eq!(i.lib.artists().len(), 1, "no second artist");
    }
}

/// A favorite of `nas`, which has the same file as `pc`.
fn favorite_on_the_nas() -> Files {
    let a = Install::new(&["nas"]);
    a.song("nas/Album/1.mp3");
    a.scan();
    let id = a.id("src://nas/Album/1.mp3");
    a.lib.toggle_favorite(FavKind::Track, &id).unwrap();
    a.backup()
}

fn away(i: &Install, folder: &Path) {
    std::fs::rename(i.root.join("nas"), i.root.join(folder)).unwrap();
}

#[test]
fn a_silent_source_keeps_its_tracks() {
    let backup = favorite_on_the_nas();
    // the silent source is scanned first, then last
    for (sources, restored_first) in [
        (["nas", "pc"], true),
        (["pc", "nas"], true),
        (["nas", "pc"], false),
    ] {
        let what = format!("{sources:?}, restored first: {restored_first}");
        let b = Install::new(&sources);
        b.song("nas/Album/1.mp3");
        b.song("pc/Copy/1.mp3");
        away(&b, Path::new("off"));
        if restored_first {
            b.restore(&backup);
        }
        assert!(b.scan().errors > 0, "{what}");
        if !restored_first {
            let done = b.restore(&backup);
            assert_eq!(done.entries["favorites"].waiting, 1, "{what}");
        }
        let own = vec!["src://nas/Album/1.mp3".to_string()];
        assert_eq!(b.favorites(), (own.clone(), 2), "{what}");
        // nor when only the other one is scanned
        b.lib.scan_source("pc").unwrap();
        assert_eq!(b.scanned().errors, 0, "{what}");
        assert_eq!(b.favorites(), (own.clone(), 2), "{what}");

        // a mount point without its disk
        let nas = b.root.join("nas");
        std::fs::create_dir(&nas).unwrap();
        assert_eq!(b.scan().errors, 0, "{what}");
        assert_eq!(b.favorites(), (own.clone(), 2), "{what}: empty");
        std::fs::remove_dir(&nas).unwrap();

        // back, but its file cannot be read yet
        std::fs::rename(b.root.join("off"), &nas).unwrap();
        let song = std::fs::read(nas.join("Album/1.mp3")).unwrap();
        std::fs::write(nas.join("Album/1.mp3"), "nothing").unwrap();
        assert_eq!(b.scan().errors, 1, "{what}");
        assert_eq!(b.favorites(), (own.clone(), 2), "{what}: not read");

        std::fs::write(nas.join("Album/1.mp3"), song).unwrap();
        assert_eq!(b.scan().errors, 0, "{what}");
        assert_eq!(b.favorites(), (own, 2), "{what}: it is back");
    }
}

#[test]
fn a_source_that_answers_without_the_file_lets_it_go() {
    let backup = favorite_on_the_nas();
    let b = Install::new(&["nas", "pc"]);
    write_mp3(&b.root.join("nas/2.mp3"), "Artist", "Album", "Two", None);
    b.song("pc/Copy/1.mp3");
    b.restore(&backup);
    assert_eq!(b.scan().errors, 0);
    assert_eq!(b.favorites(), (vec!["src://pc/Copy/1.mp3".into()], 2));
}

/// The restored `config.toml` is read by the next start only.
#[test]
fn a_source_of_the_restored_config_is_declared() {
    let own = "src://nas/Album/1.mp3";
    for (declared, favorite) in [("nas", own), ("pc", "src://pc/Copy/1.mp3")] {
        let mut backup = favorite_on_the_nas();
        let config = format!("port = 3000\n[[sources]]\nid = \"{declared}\"\nname = \"x\"\n");
        backup.push(("config.toml".into(), config.into_bytes()));
        for restored_first in [true, false] {
            let b = Install::new(&["pc"]);
            b.song("pc/Copy/1.mp3");
            if restored_first {
                b.restore(&backup);
            }
            b.scan();
            if !restored_first {
                b.restore(&backup);
            }
            assert_eq!(b.favorites().0, [favorite], "{declared} {restored_first}");
            b.scan();
            assert_eq!(b.favorites().0, [favorite], "{declared} {restored_first}");
        }
    }
}

#[test]
fn the_copy_chosen_for_a_spotify_track_follows_its_file() {
    let a = Install::new(&["music"]);
    a.song("music/Album/1.mp3");
    a.scan();
    let old = "src://music/Album/1.mp3";
    spotify_match::remember_choice(&a.sources, SPOTIFY, old).unwrap();
    let backup = a.backup();

    for restored_first in [true, false] {
        let b = Install::new(&["other"]);
        b.song("other/Moved/1.mp3");
        if restored_first {
            b.restore(&backup);
            assert_eq!(b.chosen(), old);
        }
        b.scan();
        if !restored_first {
            b.restore(&backup);
        }
        assert_eq!(b.chosen(), "src://other/Moved/1.mp3");
        assert_eq!(b.favorites().1, 1, "no double");
    }

    // an online copy has no file to follow
    let video = "src://music/video/x";
    spotify_match::remember_choice(&a.sources, SPOTIFY, video).unwrap();
    let b = Install::new(&["other"]);
    b.restore(&a.backup());
    assert_eq!((b.chosen(), b.favorites().1), (video.into(), 0));
}

#[test]
fn the_message_tells_what_is_missing() {
    let a = Install::new(&["music"]);
    a.song("music/1.mp3");
    a.scan();
    let id = a.id("src://music/1.mp3");
    let play = |ids: &[&str]| {
        let plays = ids.iter().zip(1..).map(|(id, at)| (*id, Some(at)));
        a.lib.record_plays(&plays.collect::<Vec<_>>()).unwrap();
    };
    play(&[&id]);
    assert_eq!(a.restore(&a.backup()).message, None);

    // a track that has left the library is in no record
    play(&[&id, "gone"]);
    let mut backup = a.backup();
    let b = Install::new(&["music"]);
    b.song("music/1.mp3");
    b.scan();
    let done = b.restore(&backup);
    assert_eq!(not_found(&done), 1);
    let message = done.message.unwrap();
    assert!(
        message.contains("1 of") && !message.contains("older"),
        "{message}"
    );

    // the same from an older Auris, where it was made
    backup.retain(|(name, _)| !name.contains("records"));
    let message = a.restore(&backup).message.unwrap();
    assert!(!message.contains("Only the Auris"), "{message}");
    // and elsewhere
    let message = Install::new(&["music"]).restore(&backup).message.unwrap();
    assert!(message.contains("Only the Auris"), "{message}");

    // a missing file and a missing record
    let done = Install::new(&["music"]).restore(&a.backup());
    let message = done.message.unwrap();
    assert!(
        message.contains("1 of") && message.contains("scan"),
        "{message}"
    );
}
