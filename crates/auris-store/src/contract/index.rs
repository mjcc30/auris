use std::collections::HashSet;

use super::{album, artist, same, track};
use crate::{Store, StoreError};

pub(super) fn tracks(store: &dyn Store) {
    let one = track("1", "src://music/é/1.flac", "Björk", "Debut");
    let two = track("2", "src://music/2.flac", "Björk", "Post");
    let mut c = store.change().unwrap();
    c.put_track(&one).unwrap();
    c.put_track(&two).unwrap();
    // a change sees what it wrote
    same(&c.track("1").unwrap(), &Some(&one));
    c.commit().unwrap();

    let v = store.view().unwrap();
    same(&v.track("1").unwrap(), &Some(&one));
    same(&v.track_by_uri(&two.uri).unwrap(), &Some(&two));
    assert_eq!(v.track_id(&two.uri).unwrap().as_deref(), Some("2"));
    assert_eq!(v.track_id("src://music/3.flac").unwrap(), None);
    assert!(v.track("3").unwrap().is_none());
    assert!(v.track("").unwrap().is_none());
    assert!(v.track_by_uri("src://music/3.flac").unwrap().is_none());
    assert_eq!(v.track_count().unwrap(), 2);
    drop(v);

    // changed, moved to another address, then an address taken by another id
    let mut moved = two.clone();
    moved.title = "Hyperballad".into();
    moved.uri = "src://music/moved.flac".into();
    let other = track("3", &one.uri, "Björk", "Debut");
    let mut c = store.change().unwrap();
    c.put_track(&moved).unwrap();
    c.put_track(&other).unwrap();
    c.commit().unwrap();

    let v = store.long_view().unwrap();
    assert!(v.track_by_uri(&two.uri).unwrap().is_none());
    same(&v.track_by_uri(&moved.uri).unwrap(), &Some(&moved));
    assert!(v.track("1").unwrap().is_none(), "an address has one track");
    let mut all = Vec::new();
    v.each_track(&mut |t| all.push(t)).unwrap();
    all.sort_by(|a, b| a.id.cmp(&b.id));
    same(&all, &[&moved, &other]);
    assert_eq!(v.damaged(), 0);
    drop(v);

    let mut c = store.change().unwrap();
    c.remove_track("2").unwrap();
    c.remove_track("not there").unwrap();
    c.commit().unwrap();
    let v = store.view().unwrap();
    assert!(v.track_by_uri(&moved.uri).unwrap().is_none());
    assert_eq!(v.track_count().unwrap(), 1);
}

/// `damage` spoils the record of the track it is given, and nothing else.
pub(crate) fn damaged_track(store: &dyn Store, damage: impl FnOnce(&str)) {
    let one = track("1", "src://music/1.flac", "Björk", "Debut");
    let mut c = store.change().unwrap();
    c.put_track(&one).unwrap();
    c.commit().unwrap();
    damage("1");

    let mut c = store.change().unwrap();
    assert!(matches!(c.track("1"), Err(StoreError::Damaged(_))));
    let by_uri = c.track_by_uri(&one.uri);
    assert!(matches!(by_uri, Err(StoreError::Damaged(_))));
    assert_eq!(c.track_id(&one.uri).unwrap().as_deref(), Some("1"));
    c.put_track(&one).unwrap();
    c.commit().unwrap();
    let v = store.view().unwrap();
    same(&v.track_by_uri(&one.uri).unwrap(), &Some(&one));
    assert_eq!(v.track_count().unwrap(), 1);
}

pub(super) fn albums_and_artists(store: &dyn Store) {
    let debut = album("a1", "Björk", "Debut");
    let post = album("a2", "Björk", "Post");
    let mut c = store.change().unwrap();
    c.put_album("björk|debut", &debut).unwrap();
    c.put_album("björk|post", &post).unwrap();
    // keys that only look like those of the artist
    c.put_album("björk", &album("a3", "", "")).unwrap();
    c.put_album("björkestra|enter", &album("a4", "", ""))
        .unwrap();
    c.put_album("björk}", &album("a5", "", "")).unwrap();
    c.put_artist("björk", &artist("b1", "Björk")).unwrap();
    assert_eq!(c.album_count("björk|").unwrap(), 2);
    assert_eq!(c.album_count("nobody|").unwrap(), 0);
    c.commit().unwrap();

    let v = store.view().unwrap();
    same(&v.album("a1").unwrap(), &Some(&debut));
    same(&v.album_by_key("björk|post").unwrap(), &Some(&post));
    same(&v.artist("b1").unwrap(), &Some(artist("b1", "Björk")));
    same(&v.artist_by_key("björk").unwrap(), &v.artist("b1").unwrap());
    assert!(v.album("b1").unwrap().is_none());
    assert!(v.artist_by_key("Björk").unwrap().is_none());
    same(&v.artists().unwrap(), &[("björk", artist("b1", "Björk"))]);
    drop(v);

    // another key for the same album, then a key taken by another album
    let mut c = store.change().unwrap();
    c.put_album("björk|debut deluxe", &debut).unwrap();
    c.put_album("björk|post", &album("a6", "Björk", "Post"))
        .unwrap();
    for id in ["a3", "a4", "a5"] {
        c.remove_album(id).unwrap();
    }
    c.put_artist("björk", &artist("b2", "Björk")).unwrap();
    c.commit().unwrap();

    let v = store.long_view().unwrap();
    assert!(v.album_by_key("björk|debut").unwrap().is_none());
    let mut keys = v.albums().unwrap();
    keys.sort_by(|a, b| a.0.cmp(&b.0));
    let keys: Vec<(&str, &str)> = keys.iter().map(|(k, a)| (&k[..], &a.id[..])).collect();
    assert_eq!(keys, [("björk|debut deluxe", "a1"), ("björk|post", "a6")]);
    assert!(v.artist("b1").unwrap().is_none());
    drop(v);

    let mut c = store.change().unwrap();
    c.remove_artist("b2").unwrap();
    c.commit().unwrap();
    assert!(store.view().unwrap().artists().unwrap().is_empty());
}

pub(super) fn kept_about_a_track(store: &dyn Store) {
    let mut c = store.change().unwrap();
    assert_eq!(c.unread_depths().unwrap(), None, "not listed yet");
    c.set_cover("1", Some(&[1; 32])).unwrap();
    c.set_cover("2", Some(&[1; 32])).unwrap();
    c.set_cover("3", Some(&[3; 32])).unwrap();
    c.set_bio("björk", "Born in Reykjavík").unwrap();
    c.set_loudness("1", -9.25).unwrap();
    c.set_loudness("2", -11.0).unwrap();
    c.set_loudness("2", -12.0).unwrap();
    c.list_unread_depths(&["1".into(), "2".into()]).unwrap();
    c.commit().unwrap();

    let mut c = store.change().unwrap();
    c.set_cover("1", Some(&[4; 32])).unwrap();
    c.set_cover("3", None).unwrap();
    c.remove_unread_depth("1").unwrap();
    c.commit().unwrap();

    let v = store.view().unwrap();
    assert_eq!(v.cover("1").unwrap(), Some([4; 32]));
    assert_eq!(v.cover("3").unwrap(), None);
    assert_eq!(v.covers().unwrap(), HashSet::from([[1; 32], [4; 32]]));
    assert_eq!(v.bio("björk").unwrap().unwrap(), "Born in Reykjavík");
    assert_eq!(v.bio("nobody").unwrap(), None);
    assert_eq!(v.loudness("1").unwrap(), Some(-9.25));
    assert_eq!(v.loudness("2").unwrap(), Some(-12.0));
    assert_eq!(v.loudness("3").unwrap(), None);
    assert_eq!(v.loudness_count().unwrap(), 2);
    assert_eq!(v.unread_depths().unwrap(), Some(vec!["2".to_string()]));
    drop(v);

    let mut c = store.change().unwrap();
    c.remove_unread_depth("2").unwrap();
    c.commit().unwrap();
    let left = store.view().unwrap().unread_depths().unwrap();
    assert_eq!(left, Some(vec![]), "listed, and all read");
}

/// Each apart from the other, and from the tracks: an id can be that of an album.
pub(super) fn marks_of_a_restore(store: &dyn Store) {
    let ids = |ids: &[&str]| ids.iter().map(ToString::to_string).collect::<HashSet<_>>();
    let mut c = store.change().unwrap();
    for id in ["t1", "a1", "b1"] {
        c.set_restored(id, true).unwrap();
    }
    c.set_restored("t1", true).unwrap();
    c.set_unread_source("nas", true).unwrap();
    c.set_unread_source("usb", true).unwrap();
    c.set_restored("not there", false).unwrap();
    assert_eq!(c.restored().unwrap(), ids(&["t1", "a1", "b1"]));
    c.commit().unwrap();

    let mut c = store.change().unwrap();
    c.set_restored("a1", false).unwrap();
    c.set_unread_source("nas", false).unwrap();
    c.commit().unwrap();
    let v = store.view().unwrap();
    assert_eq!(v.restored().unwrap(), ids(&["t1", "b1"]));
    assert_eq!(v.unread_sources().unwrap(), ids(&["usb"]));
    assert_eq!(v.track_count().unwrap(), 0);
}
