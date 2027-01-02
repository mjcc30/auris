use std::collections::BTreeMap;

use auris_core::{
    AppQueue, Bookmark, FavKind, Favorites, HistoryEntry, PinKind, Pins, Playlist, ShareKind,
    ShareLink, SkipEntry, UserData,
};

use super::{album, artist, json, same, track};
use crate::Store;

pub(super) fn favorites_and_pins(store: &dyn Store) {
    let mut c = store.change().unwrap();
    for id in ["z", "a", "m"] {
        assert!(c.set_favorite(FavKind::Track, id, true).unwrap());
    }
    assert!(!c.set_favorite(FavKind::Track, "a", true).unwrap());
    // the same id is another favorite in another list
    assert!(c.set_favorite(FavKind::Album, "a", true).unwrap());
    assert!(c.set_favorite(FavKind::Artist, "b", true).unwrap());
    assert!(!c.set_favorite(FavKind::Artist, "a", false).unwrap());
    assert!(c.set_pin(PinKind::Radio, "r", true).unwrap());
    assert!(c.set_pin(PinKind::Playlist, "p", true).unwrap());
    assert!(c.set_pin(PinKind::Album, "a", true).unwrap());
    c.commit().unwrap();

    let v = store.view().unwrap();
    assert_eq!(v.favorites().unwrap().tracks, ["z", "a", "m"]);
    assert_eq!(v.favorites().unwrap().albums, ["a"]);
    assert_eq!(v.favorites().unwrap().artists, ["b"]);
    let pins = v.pins().unwrap();
    assert_eq!(
        [pins.albums, pins.playlists, pins.radios],
        [["a"], ["p"], ["r"]]
    );
    drop(v);

    let mut c = store.change().unwrap();
    assert!(c.set_favorite(FavKind::Track, "z", false).unwrap());
    assert!(c.set_favorite(FavKind::Track, "z", true).unwrap());
    assert!(c.set_pin(PinKind::Radio, "r", false).unwrap());
    c.commit().unwrap();
    let v = store.view().unwrap();
    assert_eq!(v.favorites().unwrap().tracks, ["a", "m", "z"]);
    assert_eq!(v.favorites().unwrap().albums, ["a"]);
    assert!(v.pins().unwrap().radios.is_empty());
}

fn play(at: i64, id: &str) -> HistoryEntry {
    HistoryEntry {
        track_id: id.into(),
        played_at: at,
    }
}

fn skip(at: i64, id: &str) -> SkipEntry {
    SkipEntry {
        track_id: id.into(),
        skipped_at: at,
    }
}

pub(super) fn history_and_skips(store: &dyn Store) {
    let mut c = store.change().unwrap();
    // one sent late takes its place; the same second keeps the order
    for (at, id) in [(10, "a"), (30, "c"), (30, "d"), (20, "b"), (30, "c")] {
        c.add_play(&play(at, id), 100).unwrap();
    }
    for (at, id) in [(5, "x"), (5, "x"), (4, "y"), (6, "z")] {
        c.add_skip(&skip(at, id), 3).unwrap();
    }
    c.commit().unwrap();

    let v = store.view().unwrap();
    let ids = |h: Vec<HistoryEntry>| h.into_iter().map(|e| e.track_id).collect::<String>();
    assert_eq!(ids(v.history().unwrap()), "abcdc");
    same(&v.history().unwrap()[1], &play(20, "b"));
    let skips = [skip(5, "x"), skip(4, "y"), skip(6, "z")];
    same(&v.skips().unwrap(), &skips);
    drop(v);

    let mut c = store.change().unwrap();
    c.add_play(&play(40, "e"), 3).unwrap();
    assert_eq!(ids(c.history().unwrap()), "dce");
    // older than all that is kept: it does not stay
    c.add_play(&play(1, "f"), 3).unwrap();
    c.commit().unwrap();
    assert_eq!(ids(store.view().unwrap().history().unwrap()), "dce");
}

fn playlist(id: &str, track_ids: &[&str]) -> Playlist {
    Playlist {
        id: id.into(),
        name: format!("List {id}"),
        track_ids: track_ids.iter().map(ToString::to_string).collect(),
        created_at: 1,
        changed_at: None,
        rules: None,
    }
}

fn share(token: &str, kind: ShareKind, id: &str) -> ShareLink {
    ShareLink {
        token: token.into(),
        kind,
        id: id.into(),
        title: "Shared".into(),
        created_at: 1,
        expires_at: Some(9),
    }
}

fn bookmark(track_id: &str, position_ms: u64) -> Bookmark {
    Bookmark {
        track_id: track_id.into(),
        position_ms,
        comment: "here".into(),
        created_at: 1,
        changed_at: 2,
    }
}

fn queue() -> AppQueue {
    AppQueue {
        track_ids: vec!["t1".into(), "t1".into()],
        current: Some("t1".into()),
        position_ms: 5,
        changed_at: 1,
        changed_by: "app".into(),
    }
}

pub(super) fn records(store: &dyn Store) {
    let mut c = store.change().unwrap();
    c.put_playlist(&playlist("p2", &["b", "a", "b"])).unwrap();
    c.put_playlist(&playlist("p1", &[])).unwrap();
    c.put_share(&share("s1", ShareKind::Album, "a1")).unwrap();
    c.set_rating("a", 5).unwrap();
    c.set_rating("a", 4).unwrap();
    c.set_rating("b", 1).unwrap();
    c.put_bookmark(&bookmark("b", 1)).unwrap();
    c.put_bookmark(&bookmark("b", 2)).unwrap();
    c.set_app_queue(Some(&queue())).unwrap();
    assert!(!c.set_match_choice("spotify:track:x", Some("u1")).unwrap());
    assert!(c.set_match_choice("spotify:track:x", Some("u2")).unwrap());
    c.commit().unwrap();

    let v = store.view().unwrap();
    let lists = [playlist("p1", &[]), playlist("p2", &["b", "a", "b"])];
    same(&v.playlists().unwrap(), &lists);
    same(&v.playlist("p2").unwrap(), &Some(&lists[1]));
    let link = share("s1", ShareKind::Album, "a1");
    same(&v.shares().unwrap(), &[&link]);
    same(&v.share("s1").unwrap(), &Some(&link));
    let ratings = BTreeMap::from([("a".to_string(), 4), ("b".to_string(), 1)]);
    assert_eq!(v.ratings().unwrap(), ratings);
    assert_eq!(v.bookmarks().unwrap(), [bookmark("b", 2)]);
    assert_eq!(v.app_queue().unwrap(), Some(queue()));
    let chosen = v.match_choice("spotify:track:x").unwrap();
    assert_eq!(chosen.as_deref(), Some("u2"));
    drop(v);

    let mut c = store.change().unwrap();
    assert!(c.remove_playlist("p2").unwrap());
    assert!(!c.remove_playlist("p2").unwrap());
    assert!(c.remove_share("s1").unwrap());
    assert!(!c.remove_share("s1").unwrap());
    c.set_rating("a", 0).unwrap();
    c.remove_bookmark("b").unwrap();
    c.set_app_queue(None).unwrap();
    assert!(c.set_match_choice("spotify:track:x", None).unwrap());
    assert!(!c.set_match_choice("spotify:track:x", None).unwrap());
    c.commit().unwrap();

    let v = store.view().unwrap();
    same(&v.playlists().unwrap(), &[&lists[0]]);
    assert!(v.playlist("p2").unwrap().is_none() && v.share("s1").unwrap().is_none());
    assert_eq!(v.ratings().unwrap(), BTreeMap::from([("b".to_string(), 1)]));
    assert!(v.bookmarks().unwrap().is_empty() && v.app_queue().unwrap().is_none());
    assert_eq!(v.match_choice("spotify:track:x").unwrap(), None);
}

/// Every kind of user data. `t1`, `a1` and `b1` are in the index, `gone` is not.
pub(crate) fn sample() -> UserData {
    let ids = |ids: &[&str]| ids.iter().map(ToString::to_string).collect();
    UserData {
        favorites: Favorites {
            tracks: ids(&["t2", "gone", "t1"]),
            albums: ids(&["a1"]),
            artists: ids(&["b1"]),
        },
        pins: Pins {
            albums: ids(&["a1"]),
            playlists: ids(&["p1"]),
            radios: ids(&["r1"]),
        },
        playlists: vec![playlist("p1", &["t1", "gone"])],
        history: vec![play(1, "t1"), play(2, "t2")],
        skips: vec![skip(9, "t1"), skip(3, "gone")],
        ratings: BTreeMap::from([("a1".into(), 5), ("t1".into(), 2)]),
        bookmarks: vec![bookmark("t1", 7)],
        app_queue: Some(queue()),
        shares: vec![share("s1", ShareKind::Track, "t1")],
        match_choices: BTreeMap::from([("spotify:track:x".into(), "u1".into())]),
        tracks: vec![
            track("t1", "src://music/1.flac", "Björk", "Debut"),
            track("t2", "src://music/2.flac", "Björk", "Debut"),
        ],
        albums: vec![("björk|debut".into(), album("a1", "Björk", "Debut"))],
        artists: vec![("björk".into(), artist("b1", "Björk"))],
    }
}

/// What was there before leaves, and what comes back is what was given.
pub(super) fn replaced(store: &dyn Store) {
    same(
        &store.view().unwrap().user_data().unwrap(),
        &UserData::default(),
    );
    let mut c = store.change().unwrap();
    c.set_favorite(FavKind::Track, "before", true).unwrap();
    c.set_pin(PinKind::Radio, "before", true).unwrap();
    c.put_playlist(&playlist("before", &[])).unwrap();
    c.add_play(&play(99, "before"), 9).unwrap();
    c.add_skip(&skip(99, "before"), 9).unwrap();
    c.set_rating("before", 1).unwrap();
    c.put_bookmark(&bookmark("before", 1)).unwrap();
    c.put_share(&share("before", ShareKind::Track, "before"))
        .unwrap();
    c.set_match_choice("before", Some("u")).unwrap();
    c.commit().unwrap();

    let mut c = store.change().unwrap();
    c.replace_all(&sample()).unwrap();
    c.commit().unwrap();
    let v = store.long_view().unwrap();
    same(&v.user_data().unwrap(), &sample());
    assert_eq!(v.damaged(), 0);
    drop(v);

    let mut c = store.change().unwrap();
    c.replace_all(&UserData::default()).unwrap();
    c.commit().unwrap();
    let v = store.view().unwrap();
    same(&v.user_data().unwrap(), &UserData::default());
    assert_eq!(v.track_count().unwrap(), 2, "the index stays");
}

/// The records come back with the ids (#1165), without making the index older.
pub(super) fn named_records(store: &dyn Store) {
    let data = sample();
    let mut c = store.change().unwrap();
    // read again since the copy
    let mut newer = data.tracks[0].clone();
    newer.title = "Read again".into();
    c.put_track(&newer).unwrap();
    // a new install found the same file and gave it another id
    c.put_track(&track("new id", &data.tracks[1].uri, "Björk", "Debut"))
        .unwrap();
    c.put_album("björk|debut", &album("new id", "Björk", "Debut"))
        .unwrap();
    c.commit().unwrap();

    let mut c = store.change().unwrap();
    c.replace_all(&data).unwrap();
    c.commit().unwrap();
    let v = store.view().unwrap();
    same(&v.track("t1").unwrap(), &Some(&newer));
    same(
        &v.track_by_uri(&data.tracks[1].uri).unwrap(),
        &Some(&data.tracks[1]),
    );
    same(
        &v.album_by_key("björk|debut").unwrap(),
        &Some(&data.albums[0].1),
    );
    same(&v.artist("b1").unwrap(), &Some(&data.artists[0].1));
    let left_out = json(&v.user_data().unwrap());
    assert_eq!(left_out["tracks"].as_array().unwrap().len(), 2);
}
