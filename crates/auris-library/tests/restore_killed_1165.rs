//! A restore is there whole or not at all, whatever the moment the program is
//! killed (#1165). A child restores two backups in turn, all the kinds of user
//! data and their records, until it is killed; the library must then hold
//! exactly one of them.

use std::io::{BufRead, BufReader, Write};
use std::path::Path;
use std::process::{Command, Stdio};
use std::sync::Arc;
use std::time::Duration;

use auris_core::{
    Album, AppQueue, Artist, Bookmark, Favorites, HistoryEntry, Playlist, ShareKind, ShareLink,
    SkipEntry, Track,
};
use auris_library::{Library, UserBackup};
use auris_sources::SourcesManager;
use flate2::{Compression, write::GzEncoder};
use serde_json::json;

const DIR: &str = "AURIS_TEST_RESTORE_DIR";
/// More kills than CI needs, for a longer measure.
const KILLS: &str = "AURIS_TEST_RESTORE_KILLS";
const TRACKS: usize = 300;

type Files = Vec<(String, Vec<u8>)>;

/// A backup of which every value names `tag`.
fn backup(tag: &str) -> Files {
    let id = |n: usize| format!("{tag}-{n:04}");
    let ids: Vec<String> = (0..TRACKS).map(id).collect();
    let tracks: Vec<Track> = ids
        .iter()
        .map(|id| {
            let mut t = Track::new(format!("src://s/{id}.flac"), "s".into());
            t.id.clone_from(id);
            t.album = format!("Album {tag}");
            t.album_artist = format!("Artist {tag}");
            t.finalize_keys();
            t
        })
        .collect();
    let album = Album {
        id: format!("{tag}-album"),
        title: format!("Album {tag}"),
        artist: format!("Artist {tag}"),
        year: None,
        cover_track_id: None,
        track_count: 0,
        duration_secs: 0.0,
        label: None,
        publisher: None,
        copyright: None,
    };
    let artist = Artist {
        id: format!("{tag}-artist"),
        name: format!("Artist {tag}"),
        album_count: 0,
        cover_track_id: None,
    };
    let records = json!({
        "albums": [(&tracks[0].album_key, &album)],
        "artists": [(&tracks[0].artist_key, &artist)],
        "tracks": tracks,
    });
    // the same keys in both, with other values: a mix would show
    let playlist = |n: usize| Playlist {
        id: format!("p{n}"),
        name: tag.into(),
        track_ids: ids.clone(),
        created_at: 1,
        changed_at: None,
        rules: None,
    };
    let share = ShareLink {
        token: "share".into(),
        kind: ShareKind::Track,
        id: ids[0].clone(),
        title: tag.into(),
        created_at: 1,
        expires_at: None,
    };
    let bookmark = |id: &String| Bookmark {
        track_id: id.clone(),
        position_ms: 1,
        comment: tag.into(),
        created_at: 1,
        changed_at: 1,
    };
    let play = |id: &String| HistoryEntry {
        track_id: id.clone(),
        played_at: 1,
    };
    let skip = |id: &String| SkipEntry {
        track_id: id.clone(),
        skipped_at: 1,
    };
    let favorites = Favorites {
        tracks: ids.clone(),
        albums: vec![album.id.clone()],
        artists: vec![artist.id.clone()],
    };
    let queue = AppQueue {
        track_ids: ids.clone(),
        current: Some(ids[1].clone()),
        position_ms: 1,
        changed_at: 1,
        changed_by: tag.into(),
    };
    let stars: serde_json::Map<_, _> = ids.iter().map(|id| (id.clone(), 3.into())).collect();
    let mut files: Files = [
        ("favorites", json!(favorites)),
        (
            "pins",
            json!({"albums": [album.id], "playlists": [], "radios": [tag]}),
        ),
        ("playlists", json!((0..5).map(playlist).collect::<Vec<_>>())),
        ("history", json!(ids.iter().map(play).collect::<Vec<_>>())),
        (
            "skips",
            json!(ids.iter().take(50).map(skip).collect::<Vec<_>>()),
        ),
        ("shares", json!([share])),
        ("app_queue", json!(queue)),
        ("ratings", json!(stars)),
        (
            "bookmarks",
            json!(ids.iter().map(bookmark).collect::<Vec<_>>()),
        ),
        ("match_choices", json!({"spotify:track:1": tag})),
    ]
    .map(|(name, value)| (format!("data/{name}.json"), value.to_string().into_bytes()))
    .into();
    let mut gz = GzEncoder::new(Vec::new(), Compression::fast());
    gz.write_all(records.to_string().as_bytes()).unwrap();
    files.push(("data/records.json.gz".into(), gz.finish().unwrap()));
    files
}

fn restore(lib: &Library, files: &Files) {
    let done = lib.restore_user_data(UserBackup::read(files).unwrap());
    done.unwrap();
}

/// What the library holds, without the records: they come from both backups.
fn state(lib: &Library) -> Vec<(&'static str, Vec<u8>)> {
    let mut files = lib.user_backup().unwrap();
    let records = files.pop().unwrap();
    assert_eq!(records.0, "data/records.json.gz");
    files
}

fn open(dir: &Path) -> Library {
    let sources = Arc::new(SourcesManager::new(vec![]).unwrap());
    // the lock of a killed process can stay for a moment
    for _ in 0..100 {
        if let Ok(lib) = Library::open(dir, sources.clone()) {
            return lib;
        }
        std::thread::sleep(Duration::from_millis(50));
    }
    Library::open(dir, sources).unwrap()
}

/// Not a test by itself: the process that is killed.
#[test]
fn child() {
    let Ok(dir) = std::env::var(DIR) else {
        return;
    };
    let lib = open(Path::new(&dir));
    let backups = ["a", "b"].map(backup);
    println!("\nready");
    // ends by itself if the test is stopped
    for _ in 0..2000 {
        backups.iter().for_each(|files| restore(&lib, files));
    }
}

#[test]
fn a_killed_restore_is_whole_or_absent_1165() {
    let dir = std::env::temp_dir().join(format!("auris-killed-{}", uuid::Uuid::new_v4()));
    let expected = {
        let lib = open(&dir);
        ["a", "b"].map(|tag| {
            restore(&lib, &backup(tag));
            state(&lib)
        })
    };
    assert_ne!(expected[0], expected[1]);
    let kills: u64 = std::env::var(KILLS).map_or(8, |n| n.parse().unwrap());
    let mut seen = [0, 0];
    for n in 0..kills {
        let mut child = Command::new(std::env::current_exe().unwrap())
            .args(["--exact", "child", "--nocapture"])
            .env(DIR, &dir)
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .spawn()
            .unwrap();
        let mut lines = BufReader::new(child.stdout.take().unwrap()).lines();
        assert!(lines.any(|line| line.unwrap() == "ready"));
        // spread over the length of a few restores
        std::thread::sleep(Duration::from_millis(1 + n * 37 % 400));
        child.kill().unwrap();
        child.wait().unwrap();

        let lib = open(&dir);
        let now = state(&lib);
        let which = expected.iter().position(|state| *state == now);
        seen[which.unwrap_or_else(|| panic!("kill {n}: half of a restore"))] += 1;
        // and what it names is there
        assert_eq!(lib.favorite_tracks().len(), TRACKS, "kill {n}");
        assert_eq!(lib.favorite_albums().len(), 1, "kill {n}");
        assert_eq!(lib.favorite_artists().len(), 1, "kill {n}");
    }
    println!("{kills} kills, state left: {seen:?}");
    let _ = std::fs::remove_dir_all(&dir);
}
