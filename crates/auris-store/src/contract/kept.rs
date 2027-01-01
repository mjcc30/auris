//! What a conversion reads from one store and writes in another, and the reset.

use auris_core::UserData;

use super::user::sample;
use super::{album, artist, same, track};
use crate::{Kept, Lost, RecordKind, Store, StoreError};

/// Also of a track or an artist without a record.
pub(super) fn each_kept(store: &dyn Store) {
    let mut c = store.change().unwrap();
    c.set_cover("1", Some(&[1; 32])).unwrap();
    c.set_cover("2", Some(&[1; 32])).unwrap();
    c.set_bio("björk", "Born in Reykjavík").unwrap();
    c.set_loudness("2", -9.25).unwrap();
    c.commit().unwrap();

    let mut all = Vec::new();
    let v = store.long_view().unwrap();
    v.each_kept(&mut |kept| all.push(format!("{kept:?}")))
        .unwrap();
    let mut wanted = [
        Kept::Cover("1", [1; 32]),
        Kept::Cover("2", [1; 32]),
        Kept::Bio("björk", "Born in Reykjavík"),
        Kept::Loudness("2", -9.25),
    ]
    .map(|kept| format!("{kept:?}"));
    all.sort();
    wanted.sort();
    assert_eq!(all, wanted);
    assert_eq!(v.damaged(), 0);
}

/// The track is there for who asks its id, and comes back under it.
pub(super) fn ids_of_lost_tracks(store: &dyn Store) {
    let one = track("1", "src://music/1.flac", "Björk", "Debut");
    let two = track("2", "src://music/2.flac", "Björk", "Debut");
    let mut c = store.change().unwrap();
    c.put_track(&one).unwrap();
    c.put_album("björk|debut", &album("a1", "Björk", "Debut"))
        .unwrap();
    c.put_artist("björk", &artist("b1", "Björk")).unwrap();
    assert_eq!(c.lost().unwrap(), []);
    c.keep_track_id(&two.uri, "2").unwrap();
    c.commit().unwrap();

    let v = store.long_view().unwrap();
    let lost = Lost {
        kind: RecordKind::Track,
        key: two.uri.clone(),
        id: "2".into(),
        damaged: true,
    };
    assert_eq!(v.lost().unwrap(), [lost]);
    assert!(matches!(v.track("2"), Err(StoreError::Damaged(_))));
    assert_eq!(v.track_id(&two.uri).unwrap().as_deref(), Some("2"));
    assert_eq!(v.damaged(), 0, "only the lists count");
    let mut ids = Vec::new();
    v.each_track(&mut |t| ids.push(t.id)).unwrap();
    assert_eq!(ids, ["1"]);
    assert_eq!(v.damaged(), 1);
    drop(v);

    let mut c = store.change().unwrap();
    c.put_track(&two).unwrap();
    c.commit().unwrap();
    let v = store.view().unwrap();
    same(&v.track_by_uri(&two.uri).unwrap(), &Some(&two));
    assert_eq!(v.lost().unwrap(), []);
}

/// What the next start finds is checked where a folder can be opened again.
pub(super) fn reset(store: &dyn Store) {
    let mut c = store.change().unwrap();
    c.replace_all(&sample()).unwrap();
    c.set_cover("t1", Some(&[1; 32])).unwrap();
    c.commit().unwrap();
    same(&store.view().unwrap().user_lists().unwrap(), &{
        UserData {
            tracks: Vec::new(),
            albums: Vec::new(),
            artists: Vec::new(),
            ..sample()
        }
    });
    store.reset().unwrap();
}
