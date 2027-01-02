//! What the new library must have of the old one, and what is refused.

use auris_core::{Favorites, Track};

use super::fixture::*;
use super::tests::*;
use super::*;
use crate::Change;
use crate::contract::{Folder, album, artist, track};

type Edit = fn(&mut dyn Change);

/// Each difference alone, in a library that is right otherwise.
#[test]
fn a_new_library_that_is_not_the_old_one_is_refused() {
    let (old, new) = (Folder::new(), Folder::new());
    healthy(&old.0);
    let from = retry(|| SledStore::copy(&old.0)).unwrap();
    let to = SqliteStore::open(&new.0, SETTINGS).unwrap();
    let wanted = fill::fill(&from, &to, &mut |picture| Ok(digest(picture))).unwrap();
    wanted.check(&to).unwrap();
    to.close().unwrap();

    let edits: [(&str, Edit); 15] = [
        ("2301 tracks", |c| c.remove_track("n3").unwrap()),
        ("2303 tracks", |c| {
            let more = track("more", "src://music/more.flac", "Many", "Songs");
            c.put_track(&more).unwrap();
        }),
        ("1 lost tracks", |c| {
            c.keep_track_id("src://music/n/3.flac", "n3").unwrap();
        }),
        ("1 albums", |c| c.remove_album("a-many").unwrap()),
        ("1 artists", |c| c.remove_artist("b-many").unwrap()),
        ("0 covers", |c| c.set_cover("n5", None).unwrap()),
        ("2 biographies", |c| c.set_bio("another", "text").unwrap()),
        ("2 loudness", |c| c.set_loudness("n6", -1.0).unwrap()),
        ("0 restored", |c| c.set_restored("n8", false).unwrap()),
        ("0 sources", |c| {
            c.set_unread_source("music", false).unwrap();
        }),
        ("depths to read", |c| c.remove_unread_depth("n7").unwrap()),
        // as many as before, and not the same
        ("user data", |c| {
            let mut playlist = c.playlists().unwrap().remove(0);
            playlist.track_ids.reverse();
            playlist.track_ids.push("n1".into());
            c.put_playlist(&playlist).unwrap();
        }),
        ("user data", |c| {
            let id = c.favorites().unwrap().tracks.remove(0);
            assert!(
                c.set_favorite(auris_core::FavKind::Track, &id, false)
                    .unwrap()
            );
        }),
        ("user data", |c| {
            let rated = c.ratings().unwrap();
            let (id, rating) = rated.first_key_value().unwrap();
            c.set_rating(id, rating % 5 + 1).unwrap();
        }),
        ("user data", |c| c.set_app_queue(None).unwrap()),
    ];
    for (what, edit) in edits {
        let other = Folder::new();
        std::fs::copy(new.0.join(SQLITE), other.0.join(SQLITE)).unwrap();
        let store = SqliteStore::open(&other.0, SETTINGS).unwrap();
        let mut c = store.change().unwrap();
        edit(&mut *c);
        c.commit().unwrap();
        let refused = wanted.check(&store);
        assert!(
            matches!(&refused, Err(StoreError::Io(m)) if m.contains(what)),
            "{what}: {refused:?}"
        );
    }
}

/// The same through a whole start: the user keeps the old library.
#[test]
fn a_track_lost_on_the_way_leaves_the_old_library() {
    let folder = Folder::new();
    healthy(&folder.0);
    // sled has ended once its file can be locked
    drop(retry(|| files::lock(&folder.0.join("library/db"))).unwrap());
    let before = old_files(&folder);
    let lose_a_track = || {
        let new = folder.0.join(WORK_DIR).join("new");
        FILLED.set(Some(Box::new(move || {
            let store = SqliteStore::open(&new, SETTINGS).unwrap();
            let mut c = store.change().unwrap();
            c.remove_track("n3").unwrap();
            c.commit().unwrap();
        })));
    };

    // the conversion alone, as sled writes in its folder when it opens it
    lose_a_track();
    let old = Old::open(&folder.0);
    let mut keep = |picture: &[u8]| Ok(digest(picture));
    let made = make(&folder.0, true, &old, SETTINGS, &plenty, &mut keep);
    drop(old);
    assert!(
        matches!(&made, Err(StoreError::Io(m)) if m.contains("2301 tracks, not 2302")),
        "{made:?}"
    );
    assert!(!folder.0.join(SQLITE).exists());
    assert!(old_files(&folder) == before, "the old folder has changed");

    lose_a_track();
    let store = start(&folder.0);
    assert!(store.old_pictures().is_some(), "not sled");
    check_healthy(&*store);
    assert_eq!(new_files(&folder.0), ["library.lock"]);
}

/// A start on a library with these records only.
fn start_on(records: impl FnOnce(&sled::Db)) -> (Folder, Box<dyn Store>) {
    let folder = Folder::new();
    let db = open_raw(&folder.0);
    records(&db);
    db.flush().unwrap();
    drop(db);
    let store = start(&folder.0);
    (folder, store)
}

fn put_track(db: &sled::Db, t: &Track) {
    put_json(db, "tracks", &t.id, t);
}

const URI: &str = "src://music/1.flac";

/// An empty library in place of one that is damaged would be the end of it: the
/// next start converts no more.
#[test]
fn a_library_that_gives_nothing_is_not_converted_to_an_empty_one() {
    let bad_track = |db: &sled::Db| put(db, "tracks", "t1", b"{");
    let address = |db: &sled::Db| put_json(db, "by_uri", URI, &"t1");
    let favorite = |db: &sled::Db| {
        let favorites = Favorites {
            tracks: vec!["t1".into()],
            ..Default::default()
        };
        put_json(db, "favs", "all", &favorites);
    };
    type Records<'a> = &'a dyn Fn(&sled::Db);
    let cases: [(&str, bool, &[Records]); 5] = [
        ("damaged", false, &[&bad_track, &address]),
        ("damaged, no address", false, &[&bad_track]),
        ("only addresses", false, &[&address]),
        // what the user made is worth it, and a scan reads the files again
        (
            "damaged, a favorite",
            true,
            &[&bad_track, &address, &favorite],
        ),
        ("empty", true, &[]),
    ];
    for (what, converted, records) in cases {
        let (folder, store) = start_on(|db| records.iter().for_each(|put| put(db)));
        assert_eq!(store.old_pictures().is_none(), converted, "{what}");
        assert_eq!(folder.0.join(SQLITE).exists(), converted, "{what}");
        let named = store.view().unwrap().favorites().unwrap().tracks.len();
        assert_eq!(named, usize::from(what.ends_with("favorite")), "{what}");
    }
}

/// The address of one track leads to another one, which has moved: both stay, and
/// a favorite goes on naming its own.
#[test]
fn a_track_whose_address_leads_to_another_one_stays() {
    let moved = "src://music/moved.flac";
    let (_folder, store) = start_on(|db| {
        put_track(db, &track("t1", moved, "Björk", "Debut"));
        put_track(db, &track("t2", URI, "Björk", "Debut"));
        put_json(db, "by_uri", moved, &"t1");
        put_json(db, "by_uri", URI, &"t1");
        let favorites = Favorites {
            tracks: vec!["t2".into()],
            ..Default::default()
        };
        put_json(db, "favs", "all", &favorites);
    });
    assert!(store.old_pictures().is_none(), "not converted");
    let v = store.view().unwrap();
    assert_eq!(v.favorites().unwrap().tracks, ["t2"]);
    let id = |uri| v.track_by_uri(uri).unwrap().unwrap().id;
    assert_eq!((id(URI), id(moved)), ("t2".into(), "t1".into()));
}

/// What a double has fills a hole, whether it comes before the track or after it.
#[test]
fn a_double_never_replaces_what_the_track_has() {
    let (_folder, store) = start_on(|db| {
        for (id, byte) in [("a", 1), ("t1", 2), ("z", 3)] {
            put_track(db, &track(id, URI, "Björk", "Debut"));
            put(db, "cover_refs", id, &[byte; 32]);
            put_json(db, "lufs", id, &-f64::from(byte));
        }
        put_json(db, "by_uri", URI, &"t1");
    });
    assert!(store.old_pictures().is_none(), "not converted");
    let v = store.view().unwrap();
    assert_eq!(v.track_count().unwrap(), 1);
    assert_eq!(v.cover("t1").unwrap(), Some([2; 32]));
    assert_eq!(v.loudness("t1").unwrap(), Some(-2.0));
}

/// An Auris of before stored a rating that was taken back. It is none, and no
/// reason to refuse the library.
#[test]
fn a_rating_of_zero_is_none() {
    let (_folder, store) = start_on(|db| {
        put(db, "ratings", "t1", &[0]);
        put(db, "ratings", "t2", &[5]);
    });
    assert!(store.old_pictures().is_none(), "not converted");
    let ratings = store.view().unwrap().ratings().unwrap();
    assert_eq!(ratings.into_iter().collect::<Vec<_>>(), [("t2".into(), 5)]);
}

/// The user names neither of them: they are made again all the same, under the id
/// that an app knows.
#[test]
fn a_damaged_album_is_made_again_from_its_tracks() {
    let t = track("t1", URI, "Björk", "Debut");
    let (_folder, store) = start_on(|db| {
        put_track(db, &t);
        put_json(db, "by_uri", URI, &"t1");
        put(db, "albums", "a1", b"?");
        put_json(db, "album_by_key", &t.album_key, &"a1");
        put(db, "artists", "b1", b"?");
        put_json(db, "artist_by_key", &t.artist_key, &"b1");
        // others, which can be read
        put_json(db, "albums", "a2", &album("a2", "Many", "Songs"));
        put_json(db, "album_by_key", "many|songs", &"a2");
        put_json(db, "artists", "b2", &artist("b2", "Many"));
        put_json(db, "artist_by_key", "many", &"b2");
    });
    assert!(store.old_pictures().is_none(), "not converted");
    let v = store.view().unwrap();
    let album = v.album_by_key(&t.album_key).unwrap().unwrap();
    assert_eq!((&album.id[..], &album.title[..]), ("a1", "Debut"));
    let artist = v.artist_by_key(&t.artist_key).unwrap().unwrap();
    assert_eq!((&artist.id[..], &artist.name[..]), ("b1", "Björk"));
    assert_eq!(v.albums().unwrap().len(), 2);
    assert_eq!(v.artists().unwrap().len(), 2);
}
