use std::sync::atomic::AtomicU64;

use auris_core::{FavKind, Track};

use super::*;
use crate::contract::{self, Folder};

/// sled keeps the lock of its folder for a moment after it is closed (#1121).
fn open(dir: &Path) -> Result<Box<dyn Store>> {
    let mut opened = open_sled(dir, None);
    for _ in 0..200 {
        if !matches!(opened, Err(StoreError::Busy(_))) {
            break;
        }
        std::thread::sleep(Duration::from_millis(25));
        opened = open_sled(dir, None);
    }
    opened
}

fn store(folder: &Folder) -> SledStore {
    let db = pictures::open_index(&folder.0, 0).unwrap();
    SledStore::on(db, &folder.0, None).unwrap()
}

/// What an Auris without this store, or a damaged disk, left in a tree.
fn raw(store: &SledStore, tree: &str, key: &str, value: &[u8]) {
    let tree = store.shared.db.open_tree(tree).unwrap();
    tree.insert(key, value).unwrap();
}

#[test]
fn contract() {
    contract::suite(&open);
}

#[test]
fn kills() {
    contract::kills(&open, "sled::tests::kills", 20);
}

#[test]
#[ignore = "long"]
fn many_kills() {
    contract::kills(&open, "sled::tests::many_kills", 200);
}

/// The contract cases sled cannot hold.
///
/// - `damages`: sled has no checksum of a value it gives back. A changed bit gives
///   a wrong value, or a list cut short, without a word, and can stop the start.
///   Only the snapshot is checked, see `snapshot`.
/// - a disk that is full for real (`full_disk_for_real` of SQLite): sled does not
///   survive it, so the store refuses a change while 64 MB are still free. That
///   refusal is what `full_disk` runs the case `full` on.
#[test]
#[ignore = "not held: sled has no checksum of its values"]
fn damages() {
    contract::damages(&open, "library/db", 20);
}

/// The free space is read once per change: the 40th one finds no room.
#[test]
fn full_disk() {
    let folder = Folder::new();
    let changes = AtomicU64::new(0);
    let free = move || {
        let n = changes.fetch_add(1, Ordering::SeqCst);
        Some(if n == 40 { 0 } else { 10_000_000_000 })
    };
    let store = open_sled(&folder.0, Some(Box::new(free))).unwrap();
    contract::full(&*store);
}

/// `AURIS_STORE_TRACKS` for another size.
#[test]
#[ignore = "a measure"]
fn wait() {
    let open = |dir: &Path, _pages| open(dir).unwrap();
    contract::wait(&open, "library/db", &[(0, 0), (0, 100)]);
}

#[test]
fn a_second_auris_is_refused_until_the_first_one_ends() {
    let folder = Folder::new();
    let first = open_sled(&folder.0, None).unwrap();
    let second = open_sled(&folder.0, None).err();
    assert!(matches!(second, Some(StoreError::Busy(_))), "{second:?}");
    drop(first);
    assert!(open(&folder.0).is_ok());
}

/// Both would wait here for ever if one waited for the other.
#[test]
fn a_view_and_a_change_do_not_wait_for_each_other() {
    let folder = Folder::new();
    let store = &store(&folder);
    let ratings = || store.view().unwrap().ratings().unwrap().len();
    let long = store.long_view().unwrap();
    std::thread::scope(|s| {
        let changed = s.spawn(|| {
            let mut c = store.change().unwrap();
            c.set_rating("a", 5).unwrap();
            assert_eq!(s.spawn(ratings).join().unwrap(), 0, "not committed");
            c.commit().unwrap();
        });
        changed.join().unwrap();
        assert!(long.ratings().unwrap().is_empty(), "the view does not move");
        assert_eq!(s.spawn(ratings).join().unwrap(), 1);
    });
}

/// A list read while a change removes, adds and replaces its records.
#[test]
fn a_list_read_during_a_change_is_the_one_of_before() {
    let folder = Folder::new();
    let store = &store(&folder);
    let mut c = store.change().unwrap();
    for id in ["b", "d", "f"] {
        c.set_loudness(id, -1.0).unwrap();
        c.set_rating(id, 1).unwrap();
    }
    c.commit().unwrap();
    let v = store.view().unwrap();
    std::thread::scope(|s| {
        let change = s.spawn(|| {
            let mut c = store.change().unwrap();
            for id in ["a", "c", "g"] {
                c.set_rating(id, 2).unwrap();
            }
            c.set_rating("b", 0).unwrap();
            c.set_rating("d", 3).unwrap();
            c.set_rating("f", 0).unwrap();
            let all: Vec<_> = c.ratings().unwrap().into_keys().collect();
            assert_eq!(all, ["a", "c", "d", "g"], "a change sees its own");
            c.commit().unwrap();
        });
        change.join().unwrap();
    });
    let all: Vec<_> = v.ratings().unwrap().into_iter().collect();
    assert_eq!(all, ["b", "d", "f"].map(|id| (id.to_string(), 1)));
}

#[test]
fn the_same_records_again_write_nothing() {
    let folder = Folder::new();
    let store = store(&folder);
    let mut t = Track::new("src://music/1.flac".into(), "music".into());
    // sled tells each write, even of the same value
    let trees = [TRACKS, BY_URI, COVER_REFS, FAVORITES];
    let trees = trees.map(|name| store.shared.db.open_tree(name).unwrap());
    let mut told = trees.map(|tree| tree.watch_prefix(""));
    let mut write = |title: &str| {
        t.title = title.into();
        let mut c = store.change().unwrap();
        c.put_track(&t).unwrap();
        c.set_cover(&t.id, Some(&[1; 32])).unwrap();
        c.set_favorite(FavKind::Track, &t.id, true).unwrap();
        c.commit().unwrap();
        let wait = Duration::from_millis(20);
        told.each_mut().map(|told| told.next_timeout(wait).is_ok())
    };
    assert_eq!(write("one"), [true; 4]);
    assert_eq!(write("one"), [false; 4]);
    assert_eq!(write("two"), [true, false, false, false]);
}

/// Before #939 the entries of an album could be left without a key.
#[test]
fn an_album_without_a_key_comes_under_its_own_id() {
    let folder = Folder::new();
    let store = store(&folder);
    let album = |id: &str| {
        serde_json::json!({"id": id, "title": "T", "artist": "A", "year": null,
            "cover_track_id": null, "track_count": 1, "duration_secs": 1.0})
        .to_string()
    };
    raw(&store, ALBUMS, "keyed", album("keyed").as_bytes());
    raw(&store, ALBUM_BY_KEY, "a|t", b"\"keyed\"");
    raw(&store, ALBUMS, "alone", album("alone").as_bytes());
    // and a key whose album is not there
    raw(&store, ALBUM_BY_KEY, "a|gone", b"\"gone\"");

    let v = store.view().unwrap();
    let mut keys: Vec<_> = v.albums().unwrap();
    keys.sort_by(|a, b| a.0.cmp(&b.0));
    let keys: Vec<_> = keys.iter().map(|(k, a)| (&k[..], &a.id[..])).collect();
    assert_eq!(keys, [("alone", "alone"), ("a|t", "keyed")]);
    assert!(v.album_by_key("a|gone").unwrap().is_none());
    drop(v);

    let mut c = store.change().unwrap();
    let alone = c.album("alone").unwrap().unwrap();
    c.put_album("a|gone", &alone).unwrap();
    c.remove_album("keyed").unwrap();
    c.commit().unwrap();
    let v = store.view().unwrap();
    assert_eq!(v.albums().unwrap().len(), 1);
    assert_eq!(v.album_by_key("a|gone").unwrap().unwrap().id, "alone");
    assert!(v.album_by_key("a|t").unwrap().is_none());
}

/// Two keys that lead to one album: the one that loses a key keeps its record.
#[test]
fn an_album_with_two_keys_loses_only_the_key_another_one_takes() {
    let folder = Folder::new();
    let store = store(&folder);
    let mut c = store.change().unwrap();
    let album = |id: &str| {
        let t = Track::new("src://s/1.mp3".into(), "s".into());
        auris_core::Album {
            id: id.into(),
            title: t.album,
            artist: t.album_artist,
            year: None,
            cover_track_id: None,
            track_count: 1,
            duration_secs: 0.0,
            label: None,
            publisher: None,
            copyright: None,
        }
    };
    c.put_album("k1", &album("one")).unwrap();
    c.commit().unwrap();
    raw(&store, ALBUM_BY_KEY, "k2", b"\"one\"");
    let mut c = store.change().unwrap();
    c.put_album("k2", &album("two")).unwrap();
    c.commit().unwrap();
    let v = store.view().unwrap();
    assert_eq!(v.album_by_key("k1").unwrap().unwrap().id, "one");
    assert_eq!(v.album_by_key("k2").unwrap().unwrap().id, "two");
}

/// A damaged record must not stop its owner from writing it again.
#[test]
fn a_damaged_record_is_told_then_written_again() {
    let folder = Folder::new();
    let store = store(&folder);
    for tree in [FAVORITES, APP_QUEUE] {
        raw(&store, tree, "all", b"{");
    }
    raw(&store, TRACKS, "t", b"{");
    raw(&store, RATINGS, "t", b"");
    raw(&store, BIOS, "b", &[0xFF]);
    raw(&store, COVER_REFS, "t", b"short");

    let v = store.view().unwrap();
    assert!(matches!(v.track("t"), Err(StoreError::Damaged(_))));
    assert!(matches!(v.bio("b"), Err(StoreError::Damaged(_))));
    assert!(matches!(v.cover("t"), Err(StoreError::Damaged(_))));
    assert!(matches!(v.app_queue(), Err(StoreError::Damaged(_))));
    assert_eq!(v.damaged(), 0, "only the lists count");
    v.each_track(&mut |_| panic!("no track can be read"))
        .unwrap();
    assert!(v.ratings().unwrap().is_empty() && v.covers().unwrap().is_empty());
    assert_eq!(v.damaged(), 3);
    assert!(v.user_data().unwrap().app_queue.is_none());
    assert_eq!(v.damaged(), 6, "the rating again, the favorites, the queue");
    drop(v);

    let mut c = store.change().unwrap();
    assert!(c.set_favorite(FavKind::Track, "a", true).unwrap());
    let mut t = Track::new("src://music/1.flac".into(), "music".into());
    t.id = "t".into();
    c.put_track(&t).unwrap();
    c.commit().unwrap();
    let v = store.view().unwrap();
    assert_eq!(v.favorites().unwrap().tracks, ["a"]);
    assert_eq!(v.track_by_uri(&t.uri).unwrap().unwrap().id, "t");
}

#[test]
fn a_damaged_track_keeps_its_id() {
    let folder = Folder::new();
    let store = store(&folder);
    contract::damaged_track(&store, |id| raw(&store, TRACKS, id, b"{"));
}

/// Auris in use must not take favorites the disk does not give for damaged ones,
/// which are none: the next favorite would replace them all. A conversion does,
/// and goes on with the rest.
#[test]
fn favorites_the_disk_does_not_give_are_not_replaced() {
    let folder = Folder::new();
    // over a quarter of a segment of sled: in a file of its own
    let long = "x".repeat(300_000);
    let first = store(&folder);
    let mut c = first.change().unwrap();
    c.set_favorite(FavKind::Track, &long, true).unwrap();
    c.set_bio("large", &long).unwrap();
    c.set_rating("t", 4).unwrap();
    c.commit().unwrap();
    drop(first);
    // sled writes the snapshot of the log when it opens it
    drop(open(&folder.0).unwrap());
    let library = folder.0.join("library");
    drop(files::retry(|| files::lock(&library.join("db"))).unwrap());
    let (blobs, away) = (library.join("blobs"), folder.0.join("away"));
    std::fs::rename(&blobs, &away).unwrap();
    std::fs::create_dir(&blobs).unwrap();

    let used = open(&folder.0).unwrap();
    let read = used.view().unwrap().favorites().map(drop);
    assert!(matches!(&read, Err(StoreError::Io(_))), "{read:?}");
    let mut c = used.change().unwrap();
    assert!(c.set_favorite(FavKind::Track, "t", true).is_err());
    assert!(c.commit().is_err());
    drop(used);

    let copy = files::retry(|| SledStore::copy(&folder.0)).unwrap();
    let v = copy.long_view().unwrap();
    assert_eq!(v.ratings().unwrap()["t"], 4);
    assert_eq!(v.damaged(), 0, "nothing lost so far");
    assert!(v.favorites().unwrap().tracks.is_empty());
    assert_eq!(v.damaged(), 1);
    v.each_kept(&mut |_| panic!("no biography can be read"))
        .unwrap();
    assert_eq!(v.damaged(), 2);
    drop(v);
    drop(copy);

    // the disk answers again
    drop(files::retry(|| files::lock(&library.join("db"))).unwrap());
    std::fs::remove_dir_all(&blobs).unwrap();
    std::fs::rename(&away, &blobs).unwrap();
    let store = open(&folder.0).unwrap();
    assert_eq!(store.view().unwrap().favorites().unwrap().tracks, [long]);
}

/// Nor what the other database would open at the next start.
#[test]
fn a_reset_leaves_nothing_to_the_next_start() {
    let folder = Folder::new();
    let first = open(&folder.0).unwrap();
    let mut c = first.change().unwrap();
    c.set_favorite(FavKind::Track, "t", true).unwrap();
    c.commit().unwrap();
    for name in [files::SQLITE, files::SQLITE_LOG[0], files::LOCK] {
        std::fs::write(folder.0.join(name), "records").unwrap();
    }
    std::fs::create_dir(folder.0.join(files::WORK_DIR)).unwrap();
    first.reset().unwrap();
    let left: Vec<_> = std::fs::read_dir(&folder.0).unwrap().flatten().collect();
    assert!(left.is_empty(), "{left:?}");
    drop(first);
    let store = open(&folder.0).unwrap();
    assert!(store.view().unwrap().favorites().unwrap().tracks.is_empty());
}

/// The trees, the keys and the values of Auris 0.9.1: it must open this folder
/// again.
#[test]
fn the_records_are_those_of_auris_0_9_1() {
    let folder = Folder::new();
    let store = store(&folder);
    let mut c = store.change().unwrap();
    let mut t = Track::new("src://s/1.mp3".into(), "s".into());
    t.id = "t".into();
    c.put_track(&t).unwrap();
    c.set_cover("t", Some(&[7; 32])).unwrap();
    c.set_loudness("t", -9.5).unwrap();
    c.set_bio("a", "text").unwrap();
    c.set_rating("t", 4).unwrap();
    c.set_favorite(FavKind::Album, "x", true).unwrap();
    c.set_match_choice("spotify:track:x", Some("src://s/1.mp3"))
        .unwrap();
    c.set_restored("t", true).unwrap();
    c.list_unread_depths(&["t".into()]).unwrap();
    c.commit().unwrap();

    let value = |tree: &str, key: &str| {
        let tree = store.shared.db.open_tree(tree).unwrap();
        tree.get(key).unwrap().map(|v| v.to_vec())
    };
    let text = |tree, key| value(tree, key).map(|v| String::from_utf8(v).unwrap());
    assert_eq!(value("tracks", "t"), serde_json::to_vec(&t).ok());
    assert_eq!(text("by_uri", "src://s/1.mp3").unwrap(), "\"t\"");
    assert_eq!(value("cover_refs", "t"), Some(vec![7; 32]));
    assert_eq!(text("lufs", "t").unwrap(), "-9.5");
    assert_eq!(text("bios", "a").unwrap(), "text");
    assert_eq!(value("ratings", "t"), Some(vec![4]));
    let favorites = r#"{"tracks":[],"albums":["x"],"artists":[]}"#;
    assert_eq!(text("favs", "all").unwrap(), favorites);
    let chosen = text("match_overrides", "spotify:track:x");
    assert_eq!(chosen.unwrap(), "src://s/1.mp3");
    assert_eq!(text("restored", "t").unwrap(), "");
    assert_eq!(text("alac_depth_unread", "t").unwrap(), "");
    assert_eq!(text("alac_depth_unread", "").unwrap(), "");
}
