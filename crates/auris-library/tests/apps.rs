//! What the Subsonic apps keep in the library (#1086).

use auris_core::{AppQueue, Bookmark, Track};
use auris_library::{Library, UserBackup};

mod common;
use common::{open, scan, tmp, write_mp3};

fn track(lib: &Library, id: &str) {
    let mut t = Track::new(format!("src://s/{id}.mp3"), "s".into());
    t.id = id.into();
    lib.upsert_track(&t).unwrap();
}

/// Oldest first.
fn history(lib: &Library) -> Vec<(String, i64)> {
    let mut h = lib.history(1000);
    h.reverse();
    h.into_iter().map(|e| (e.track_id, e.played_at)).collect()
}

fn own(plays: &[(&str, i64)]) -> Vec<(String, i64)> {
    plays.iter().map(|(id, at)| (id.to_string(), *at)).collect()
}

#[test]
fn late_plays_are_sorted_and_counted_once() {
    let root = tmp("plays");
    std::fs::create_dir_all(root.join("music")).unwrap();
    let lib = open(&root);
    lib.record_plays(&[("b", Some(20)), ("a", Some(10)), ("b", Some(20))])
        .unwrap();
    assert_eq!(history(&lib), own(&[("a", 10), ("b", 20)]));
    lib.record_plays(&[("b", Some(30)), ("c", Some(20))])
        .unwrap();
    let want = own(&[("a", 10), ("b", 20), ("c", 20), ("b", 30)]);
    assert_eq!(history(&lib), want);
    // now, and the same track again right after it
    lib.record_plays(&[("a", None), ("a", None)]).unwrap();
    assert_eq!(history(&lib).len(), 5);

    // a backup has the most recent first
    let backup = serde_json::to_vec(&lib.history(500)).unwrap();
    let backup = UserBackup::read(&[("data/history.json".into(), backup)]).unwrap();
    lib.restore_user_data(backup).unwrap();
    assert_eq!(history(&lib)[..4], want);

    // full: the oldest leave, and a play older than all of them does not enter
    let plays: Vec<_> = (100..600).map(|at| ("d", Some(at))).collect();
    lib.record_plays(&plays).unwrap();
    lib.record_plays(&[("old", Some(1))]).unwrap();
    let h = history(&lib);
    assert_eq!((h.len(), &h[0]), (500, &("d".to_string(), 101)));
    drop(lib);
    let _ = std::fs::remove_dir_all(&root);
}

#[test]
fn the_queue_of_the_apps_survives_a_restart() {
    let root = tmp("queue");
    std::fs::create_dir_all(root.join("music")).unwrap();
    let lib = open(&root);
    assert_eq!(lib.app_queue(), None);
    track(&lib, "a");
    track(&lib, "b");
    let mut queue = AppQueue {
        track_ids: vec!["b".into(), "gone".into(), "a".into()],
        current: Some("a".into()),
        position_ms: 1234,
        changed_at: 99,
        changed_by: "App".into(),
    };
    lib.set_app_queue(Some(&queue)).unwrap();
    drop(lib);
    let lib = open(&root);
    queue.track_ids.remove(1);
    assert_eq!(lib.app_queue().as_ref(), Some(&queue));

    // the position belongs to the current track
    queue.current = Some("gone".into());
    queue.track_ids.push("gone".into());
    lib.set_app_queue(Some(&queue)).unwrap();
    let left = lib.app_queue().unwrap();
    assert_eq!((left.current, left.position_ms), (None, 0));

    lib.set_app_queue(None).unwrap();
    assert_eq!(lib.app_queue(), None);
    drop(lib);
    let _ = std::fs::remove_dir_all(&root);
}

#[test]
fn ratings_and_bookmarks_survive_a_restart_and_are_restored() {
    let root = tmp("marks");
    std::fs::create_dir_all(root.join("music")).unwrap();
    let lib = open(&root);
    lib.set_rating("a", 9).unwrap();
    lib.set_rating("b", 2).unwrap();
    lib.set_rating("b", 0).unwrap();
    lib.set_rating("none", 0).unwrap();
    lib.set_bookmark("a", 10, "x").unwrap();
    let first = lib.bookmarks()[0].clone();
    lib.set_bookmark("a", 20, "").unwrap();
    drop(lib);
    let lib = open(&root);
    assert_eq!(lib.ratings(), [("a".to_string(), 5)].into());
    let saved = lib.bookmarks();
    assert_eq!((saved.len(), saved[0].position_ms), (1, 20));
    assert_eq!(saved[0].created_at, first.created_at);
    lib.delete_bookmark("none").unwrap();

    // a restore replaces what is there
    let restore = |ratings: &str, bookmarks: &[Bookmark]| {
        let files = [
            ("data/ratings.json".into(), ratings.into()),
            (
                "data/bookmarks.json".into(),
                serde_json::to_vec(bookmarks).unwrap(),
            ),
        ];
        let backup = UserBackup::read(&files).unwrap();
        lib.restore_user_data(backup).unwrap();
    };
    restore(r#"{"c":1}"#, std::slice::from_ref(&first));
    assert_eq!(lib.ratings(), [("c".to_string(), 1)].into());
    assert_eq!(lib.bookmarks(), std::slice::from_ref(&first));
    restore("{}", &[]);
    assert!(lib.ratings().is_empty() && lib.bookmarks().is_empty());
    drop(lib);
    let _ = std::fs::remove_dir_all(&root);
}

#[test]
fn an_album_entry_is_the_one_of_the_album_without_its_tracks() {
    let root = tmp("album-entry");
    write_mp3(&root.join("music/1.mp3"), "Alpha", "First", "One", None);
    let lib = open(&root);
    scan(&lib);
    let id = lib.albums()[0].id.clone();
    let entry = lib.album_entry(&id).unwrap();
    assert_eq!(
        (entry.artist.as_str(), entry.title.as_str()),
        ("Alpha", "First")
    );
    assert_eq!(entry.id, lib.album(&id).unwrap().0.id);
    assert!(lib.album_entry("none").is_none());
    drop(lib);
    let _ = std::fs::remove_dir_all(&root);
}

#[test]
fn an_album_and_its_artist_name_the_track_of_their_cover() {
    let root = tmp("cover-id");
    let music = root.join("music");
    write_mp3(&music.join("1.mp3"), "Alpha", "First", "One", Some(b"jpg"));
    write_mp3(&music.join("2.mp3"), "Beta", "Second", "Two", None);
    let lib = open(&root);
    scan(&lib);
    let song = lib.tracks().into_iter().find(|t| t.has_cover).unwrap().id;
    let expect = |name: &str| (name == "Alpha").then(|| song.clone());
    for a in lib.albums() {
        assert_eq!(lib.cover_track_id(&a.id), expect(&a.artist), "{}", a.title);
    }
    for a in lib.artists() {
        assert_eq!(lib.cover_track_id(&a.id), expect(&a.name), "{}", a.name);
    }
    assert_eq!(lib.cover_track_id(&song), None);
    drop(lib);
    let _ = std::fs::remove_dir_all(&root);
}
