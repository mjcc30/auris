//! A library as Auris 0.9.1 left it, written here tree by tree, and what it must
//! become.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use auris_core::{FavKind, UserData};
use serde::Serialize;

use crate::contract::{Folder, album, artist, same, sample, track};
use crate::files::retry;
use crate::{Digest, Kept, Lost, RecordKind, Store, StoreError};

/// More than two changes of the conversion.
pub(super) const TRACKS: usize = 2300;

pub(super) fn open_raw(dir: &Path) -> sled::Db {
    retry(|| sled::open(dir.join("library"))).unwrap()
}

pub(super) fn put(db: &sled::Db, tree: &str, key: &str, value: &[u8]) {
    db.open_tree(tree).unwrap().insert(key, value).unwrap();
}

pub(super) fn put_json(db: &sled::Db, tree: &str, key: &str, value: &impl Serialize) {
    put(db, tree, key, &serde_json::to_vec(value).unwrap());
}

/// Stands for the file of a picture.
pub(super) fn digest(picture: &[u8]) -> Digest {
    [picture[0]; 32]
}

/// What a healthy library has: an index of `TRACKS` tracks, and every kind of
/// user data.
pub(super) fn healthy(dir: &Path) {
    let db = open_raw(dir);
    for n in 0..TRACKS {
        let mut t = track(
            &format!("n{n}"),
            &format!("src://music/n/{n}.flac"),
            "Many",
            "Songs",
        );
        t.has_cover = n == 5;
        put_json(&db, "tracks", &t.id, &t);
        put_json(&db, "by_uri", &t.uri, &t.id);
    }
    let mut many = album("a-many", "Many", "Songs");
    many.cover_track_id = Some("n5".into());
    let key = track("", "", "Many", "Songs").album_key;
    put_json(&db, "albums", "a-many", &many);
    put_json(&db, "album_by_key", &key, &"a-many");
    put_json(&db, "artists", "b-many", &artist("b-many", "Many"));
    put_json(&db, "artist_by_key", "many", &"b-many");
    put(&db, "cover_refs", "n5", &[5; 32]);
    put(&db, "bios", "many", "Born in Reykjavík".as_bytes());
    put_json(&db, "lufs", "n5", &-9.25);
    for id in ["", "n7"] {
        put(&db, "alac_depth_unread", id, &[]);
    }
    put(&db, "restored", "n8", &[]);
    put(&db, "unread_sources", "music", &[]);

    let data = sample();
    for t in &data.tracks {
        put_json(&db, "tracks", &t.id, t);
        put_json(&db, "by_uri", &t.uri, &t.id);
    }
    for (key, a) in &data.albums {
        put_json(&db, "albums", &a.id, a);
        put_json(&db, "album_by_key", key, &a.id);
    }
    for (key, a) in &data.artists {
        put_json(&db, "artists", &a.id, a);
        put_json(&db, "artist_by_key", key, &a.id);
    }
    put_user(&db, &data);
    db.flush().unwrap();
}

pub(super) fn put_user(db: &sled::Db, data: &UserData) {
    put_json(db, "favs", "all", &data.favorites);
    put_json(db, "pins", "all", &data.pins);
    put_json(db, "history", "all", &data.history);
    put_json(db, "skips", "all", &data.skips);
    put_json(db, "app_queue", "all", &data.app_queue);
    for p in &data.playlists {
        put_json(db, "playlists", &p.id, p);
    }
    for s in &data.shares {
        put_json(db, "shares", &s.token, s);
    }
    for (id, rating) in &data.ratings {
        put(db, "ratings", id, &[*rating]);
    }
    for b in &data.bookmarks {
        put_json(db, "bookmarks", &b.track_id, b);
    }
    for (key, uri) in &data.match_choices {
        put(db, "match_overrides", key, uri.as_bytes());
    }
}

/// The lists of `data`, without the records they name.
pub(super) fn lists(data: UserData) -> UserData {
    UserData {
        tracks: Vec::new(),
        albums: Vec::new(),
        artists: Vec::new(),
        ..data
    }
}

/// `healthy`, as read from `store`.
pub(super) fn check_healthy(store: &dyn Store) {
    let v = store.long_view().unwrap();
    same(&v.user_lists().unwrap(), &lists(sample()));
    assert_eq!(v.track_count().unwrap(), TRACKS + 2);
    for n in [0, 5, TRACKS - 1] {
        let uri = format!("src://music/n/{n}.flac");
        let t = v.track_by_uri(&uri).unwrap().unwrap();
        assert_eq!((t.id, t.artist), (format!("n{n}"), "Many".into()));
    }
    let mut albums = v.albums().unwrap();
    albums.sort_by(|a, b| a.1.id.cmp(&b.1.id));
    let ids: Vec<_> = albums.iter().map(|(_, a)| &a.id[..]).collect();
    assert_eq!(ids, ["a-many", "a1"]);
    assert_eq!(albums[0].1.cover_track_id.as_deref(), Some("n5"));
    assert_eq!(v.artist_by_key("many").unwrap().unwrap().id, "b-many");
    assert_eq!(v.artists().unwrap().len(), 2);
    let mut kept = Vec::new();
    v.each_kept(&mut |k| kept.push(format!("{k:?}"))).unwrap();
    let wanted = [
        Kept::Cover("n5", [5; 32]),
        Kept::Bio("many", "Born in Reykjavík"),
        Kept::Loudness("n5", -9.25),
    ];
    assert_eq!(kept, wanted.map(|k| format!("{k:?}")));
    assert_eq!(v.unread_depths().unwrap(), Some(vec!["n7".into()]));
    assert!(v.restored().unwrap().into_iter().eq(["n8"]));
    assert!(v.unread_sources().unwrap().into_iter().eq(["music"]));
    assert_eq!((v.damaged(), v.lost().unwrap().len()), (0, 0));
}

/// Adds to `healthy` what Auris 0.9 and a damaged disk can leave.
pub(super) fn add_damages(dir: &Path) {
    let db = open_raw(dir);
    let double = |id: &str, uri: &str, title: &str| {
        let mut t = track(id, uri, "Björk", "Debut");
        t.title = title.into();
        put_json(&db, "tracks", id, &t);
    };
    // the address leads to `t1`; the user data names `old1` too
    double("old1", "src://music/1.flac", "an older record");
    // the one the address leads to is damaged
    double("old2", "src://music/2.flac", "instead");
    put(&db, "tracks", "t2", b"{\"id\":\"t2");
    // the address leads nowhere
    double("free1", "src://music/free.flac", "the first one");
    double("free2", "src://music/free.flac", "the second one");
    // no record can replace these two
    put(&db, "tracks", "n9", &[0; 40]);
    put_json(&db, "by_uri", "src://music/gone.flac", &"gone");

    put(&db, "albums", "a1", b"?");
    put(&db, "artists", "b1", b"?");
    let alone = album("a-alone", "Nobody", "No key");
    put_json(&db, "albums", "a-alone", &alone);

    put(&db, "cover_refs", "old1", &[1; 32]);
    put(&db, "cover_refs", "free1", &[2; 32]);
    put(&db, "cover_refs", "free2", &[3; 32]);
    put_json(&db, "lufs", "old1", &-20.5);
    put(&db, "alac_depth_unread", "old1", &[]);
    put(&db, "restored", "free2", &[]);

    let mut data = sample();
    for id in ["old1", "old2", "free2", "n9"] {
        data.favorites.tracks.push(id.into());
        data.playlists[0].track_ids.push(id.into());
    }
    data.history[0].track_id = "old1".into();
    data.skips[0].track_id = "old1".into();
    data.bookmarks[0].track_id = "old1".into();
    data.ratings.insert("old1".into(), 5);
    data.ratings.insert("old2".into(), 3);
    data.app_queue.as_mut().unwrap().current = Some("old1".into());
    data.shares[0].id = "old1".into();
    db.open_tree("bookmarks").unwrap().clear().unwrap();
    put_user(&db, &data);
    db.flush().unwrap();
}

/// `add_damages`, as read from the new library.
pub(super) fn check_damages(store: &dyn Store) {
    let v = store.long_view().unwrap();
    let user = v.user_lists().unwrap();
    assert_eq!(user.favorites.tracks, ["t2", "gone", "t1", "free1", "n9"]);
    let listed = &user.playlists[0].track_ids;
    assert_eq!(listed, &["t1", "gone", "t1", "t2", "free1", "n9"]);
    let others = [
        &user.history[0].track_id,
        &user.skips[0].track_id,
        &user.bookmarks[0].track_id,
        user.app_queue.as_ref().unwrap().current.as_ref().unwrap(),
        &user.shares[0].id,
    ];
    assert_eq!(others, ["t1"; 5]);
    // what the record that stays had wins
    let ratings = [("a1", 5), ("t1", 2), ("t2", 3)].map(|(id, r)| (id.to_string(), r));
    assert_eq!(user.ratings, BTreeMap::from(ratings));

    let title = |uri: &str| {
        let t = v.track_by_uri(uri).unwrap().unwrap();
        (t.id, t.title)
    };
    assert_eq!(title("src://music/1.flac").0, "t1");
    assert_ne!(title("src://music/1.flac").1, "an older record");
    let instead = ("t2".to_string(), "instead".to_string());
    assert_eq!(title("src://music/2.flac"), instead);
    let free = ("free1".to_string(), "the first one".to_string());
    assert_eq!(title("src://music/free.flac"), free);
    for id in ["old1", "old2", "free2"] {
        assert!(v.track(id).unwrap().is_none(), "{id}");
    }
    let mut lost = v.lost().unwrap();
    lost.sort();
    let wanted = [
        ("src://music/gone.flac", "gone"),
        ("src://music/n/9.flac", "n9"),
    ];
    let wanted = wanted.map(|(uri, id)| Lost {
        kind: RecordKind::Track,
        key: uri.into(),
        id: id.into(),
        damaged: true,
    });
    assert_eq!(lost, wanted);

    // made again from their tracks, under the ids the favorites have
    let debut = v.album_by_key("björk|debut").unwrap();
    let debut = debut.or_else(|| v.album("a1").unwrap()).unwrap();
    assert_eq!((&debut.id[..], &debut.title[..]), ("a1", "Debut"));
    let bjork = v.artist_by_key("björk").unwrap().unwrap();
    assert_eq!((&bjork.id[..], &bjork.name[..]), ("b1", "Björk"));
    assert!(v.album_by_key("a-alone").unwrap().is_some());

    assert_eq!(v.cover("t1").unwrap(), Some([1; 32]), "fills a hole");
    assert_eq!(v.cover("free1").unwrap(), Some([2; 32]));
    assert_eq!(v.cover("free2").unwrap(), None);
    assert_eq!(v.loudness("t1").unwrap(), Some(-20.5));
    let mut unread = v.unread_depths().unwrap().unwrap();
    unread.sort();
    assert_eq!(unread, ["n7", "t1"]);
    assert!(v.restored().unwrap().contains("free1"));
    drop(v);

    // a scan that finds the file again repairs the record in place
    let mut c = store.change().unwrap();
    let uri = "src://music/n/9.flac";
    let id = c.track_id(uri).unwrap().unwrap();
    assert!(matches!(c.track(&id), Err(StoreError::Damaged(_))));
    c.put_track(&track(&id, uri, "Many", "Songs")).unwrap();
    assert!(!c.set_favorite(FavKind::Track, "n9", true).unwrap());
    assert_eq!(c.track("n9").unwrap().unwrap().uri, uri);
}

/// Every file of the folders of sled, once sled has let go of them.
pub(super) fn old_files(folder: &Folder) -> BTreeMap<PathBuf, Vec<u8>> {
    fn add(dir: &Path, all: &mut BTreeMap<PathBuf, Vec<u8>>) {
        for entry in std::fs::read_dir(dir).into_iter().flatten().flatten() {
            let path = entry.path();
            if path.is_dir() {
                add(&path, all);
            } else {
                let bytes = retry(|| std::fs::read(&path)).unwrap();
                all.insert(path, bytes);
            }
        }
    }
    let mut all = BTreeMap::new();
    for dir in crate::DATA_DIRS {
        add(&folder.0.join(dir), &mut all);
    }
    all
}
