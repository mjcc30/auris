//! What the library has confirmed to the user survives a crash (#1160). Each
//! change is made by a process that stops as soon as it has its answer, without
//! closing the library: sled alone writes on a timer of 500 ms.

use std::path::Path;
use std::process::Command;
use std::sync::Arc;

use auris_core::{
    AppQueue, Bookmark, FavKind, Favorites, HistoryEntry, PinKind, Pins, Playlist, ShareKind, Track,
};
use auris_library::Library;
use auris_sources::SourcesManager;

const CASE: &str = "AURIS_TEST_CONFIRMED_CASE";
const DIR: &str = "AURIS_TEST_CONFIRMED_DIR";

/// Name, change, and whether it is there.
type Case = (&'static str, fn(&Library), fn(&Library) -> bool);

fn bookmark(track_id: &str) -> Bookmark {
    Bookmark {
        track_id: track_id.into(),
        position_ms: 1,
        comment: String::new(),
        created_at: 1,
        changed_at: 1,
    }
}

fn playlist(id: &str) -> Playlist {
    Playlist {
        id: id.into(),
        name: id.into(),
        track_ids: vec!["t1".into()],
        created_at: 1,
        changed_at: None,
        rules: None,
    }
}

const CASES: [Case; 19] = [
    (
        "favorite",
        |l| assert!(l.toggle_favorite(FavKind::Track, "t1").unwrap()),
        |l| l.favorites().tracks == ["t1"],
    ),
    (
        "favorites",
        |l| {
            let items = [(FavKind::Album, "a"), (FavKind::Artist, "b")];
            l.set_favorites(&items, true).unwrap()
        },
        |l| l.favorites().albums == ["a"] && l.favorites().artists == ["b"],
    ),
    (
        "favorites restored",
        |l| {
            let tracks = vec!["t1".into(), "t2".into()];
            let f = Favorites {
                tracks,
                ..Default::default()
            };
            l.restore_favorites(&f).unwrap()
        },
        |l| l.favorites().tracks.len() == 2,
    ),
    (
        "pin",
        |l| assert!(l.toggle_pin(PinKind::Radio, "r").unwrap()),
        |l| l.pins().radios == ["r"],
    ),
    (
        "pins restored",
        |l| {
            let albums = vec!["a".into()];
            let p = Pins {
                albums,
                ..Default::default()
            };
            l.restore_pins(&p).unwrap()
        },
        |l| l.pins().albums == ["a"],
    ),
    (
        "playlist",
        |l| drop(l.create_playlist("New", vec!["t1".into()]).unwrap()),
        |l| l.playlists().iter().any(|p| p.name == "New"),
    ),
    (
        // its page is too large for the main file of sled
        "large playlist",
        |l| {
            let ids = (0..6000).map(|n| format!("{n:036}")).collect();
            drop(l.create_playlist("Large", ids).unwrap())
        },
        |l| l.playlists().iter().any(|p| p.track_ids.len() == 6000),
    ),
    (
        "playlist changed",
        |l| drop(l.add_to_playlist("kept", vec!["t2".into()]).unwrap()),
        |l| l.playlist("kept").unwrap().0.track_ids == ["t1", "t2"],
    ),
    (
        "playlist deleted",
        |l| assert!(l.delete_playlist("kept").unwrap()),
        |l| l.playlist("kept").is_none(),
    ),
    (
        "playlists restored",
        |l| {
            l.restore_playlists(&[playlist("x"), playlist("y")])
                .unwrap()
        },
        |l| l.playlists().len() == 3,
    ),
    (
        "share",
        |l| drop(l.create_share(ShareKind::Track, "t1", "T", None).unwrap()),
        |l| l.shares().len() == 2,
    ),
    (
        "share revoked",
        |l| assert!(l.delete_share(&l.shares()[0].token).unwrap()),
        |l| l.shares().is_empty(),
    ),
    (
        "rating",
        |l| l.set_rating("t1", 4).unwrap(),
        |l| l.ratings().get("t1") == Some(&4),
    ),
    (
        "ratings restored",
        |l| {
            let ratings = [("t2".to_string(), 5), ("t3".to_string(), 1)];
            l.restore_ratings(&ratings.into()).unwrap()
        },
        |l| l.ratings() == [("t2".to_string(), 5), ("t3".to_string(), 1)].into(),
    ),
    (
        "bookmark",
        |l| l.set_bookmark("t1", 5, "here").unwrap(),
        |l| l.bookmarks().iter().any(|b| b.track_id == "t1"),
    ),
    (
        "bookmark deleted",
        |l| l.delete_bookmark("old").unwrap(),
        |l| l.bookmarks().is_empty(),
    ),
    (
        "bookmarks restored",
        |l| {
            l.restore_bookmarks(&[bookmark("t1"), bookmark("t2")])
                .unwrap()
        },
        |l| {
            let ids: Vec<_> = l.bookmarks().into_iter().map(|b| b.track_id).collect();
            ids == ["t1", "t2"]
        },
    ),
    (
        "app queue",
        |l| {
            let queue = AppQueue {
                track_ids: vec!["t1".into()],
                current: Some("t1".into()),
                position_ms: 9,
                changed_at: 1,
                changed_by: "app".into(),
            };
            l.set_app_queue(Some(&queue)).unwrap()
        },
        |l| l.app_queue().is_some_and(|q| q.position_ms == 9),
    ),
    (
        "history",
        |l| {
            l.record_plays(&[("t1", Some(10)), ("t2", Some(20))])
                .unwrap();
            let mut h = l.history(10);
            h.push(HistoryEntry {
                track_id: "t3".into(),
                played_at: 5,
            });
            l.restore_history(&h).unwrap()
        },
        |l| l.history(10).len() == 3,
    ),
];

fn open(dir: &Path) -> Library {
    let sources = Arc::new(SourcesManager::new(vec![]).unwrap());
    Library::open(dir, sources).unwrap()
}

/// Not a test by itself: the process that each case starts.
#[test]
fn child() {
    let (Ok(case), Ok(dir)) = (std::env::var(CASE), std::env::var(DIR)) else {
        return;
    };
    let lib = open(Path::new(&dir));
    if case == "prepare" {
        let mut t = Track::new("src://s/1.flac".into(), "s".into());
        t.id = "t1".into();
        t.finalize_keys();
        lib.upsert_track(&t).unwrap();
        lib.restore_playlists(&[playlist("kept")]).unwrap();
        lib.create_share(ShareKind::Track, "t1", "T", None).unwrap();
        lib.restore_bookmarks(&[bookmark("old")]).unwrap();
        lib.flush().unwrap();
    } else {
        let (_, change, _) = CASES.iter().find(|c| c.0 == case).unwrap();
        change(&lib);
    }
    // nothing is dropped, so sled writes nothing more
    std::process::exit(0);
}

fn run(case: &str, dir: &Path) {
    let out = Command::new(std::env::current_exe().unwrap())
        .args(["--exact", "child", "--nocapture"])
        .env(CASE, case)
        .env(DIR, dir)
        .output()
        .unwrap();
    assert!(out.status.success(), "{case}: {out:?}");
}

#[test]
fn a_confirmed_change_survives_a_crash_1160() {
    let root = std::env::temp_dir().join(format!("auris-confirmed-{}", uuid::Uuid::new_v4()));
    let lost = |(name, _, is_there): &Case| {
        let dir = root.join(name.replace(' ', "-"));
        run("prepare", &dir);
        run(name, &dir);
        (!is_there(&open(&dir))).then_some(*name)
    };
    let lost: Vec<_> = CASES
        .chunks(5)
        .flat_map(|some| {
            std::thread::scope(|s| {
                let running: Vec<_> = some.iter().map(|c| s.spawn(move || lost(c))).collect();
                let ended = running.into_iter().map(|t| t.join().unwrap());
                ended.collect::<Vec<_>>()
            })
        })
        .flatten()
        .collect();
    let _ = std::fs::remove_dir_all(&root);
    assert!(lost.is_empty(), "confirmed, then lost: {lost:?}");
}
