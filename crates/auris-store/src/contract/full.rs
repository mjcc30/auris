use auris_core::{FavKind, Playlist};

use super::{same, track};
use crate::{Change, Result, Store, StoreError};

/// About 20 KB, in the index and in the user data.
fn write(c: &mut dyn Change, n: usize) -> Result<()> {
    let id = format!("full-{n}");
    c.set_favorite(FavKind::Track, &id, true)?;
    let mut t = track(&id, &format!("src://music/{n}"), "a", "b");
    t.lyrics = Some("la ".repeat(5000));
    c.put_track(&t)?;
    c.put_playlist(&Playlist {
        id: id.clone(),
        name: "x".repeat(5000),
        track_ids: vec![id],
        created_at: 0,
        changed_at: None,
        rules: None,
    })
}

/// A long work can need more room than a change (#956).
pub(super) fn room(store: &dyn Store) {
    assert_eq!(store.check_room(0), Ok(()));
    assert_eq!(store.check_room(1), Ok(()));
    let refused = store.check_room(u64::MAX / 2);
    assert!(matches!(refused, Err(StoreError::DiskFull(_))));
}

/// `store` is on a disk, real or not, that has room for a few MB at most.
pub(crate) fn full(store: &dyn Store) {
    let mut done = 0;
    let refused = loop {
        let mut c = store.change().unwrap();
        let written = write(&mut *c, done);
        match written {
            Ok(()) => match c.commit() {
                Ok(()) => done += 1,
                Err(e) => break e,
            },
            Err(e) => {
                // the caller that goes on does not save a half: the first write,
                // the favorite, had room
                let _ = c.set_rating("after the error", 1);
                assert!(c.commit().is_err());
                break e;
            }
        }
        assert!(done < 1000, "never full");
    };
    assert!(matches!(refused, StoreError::DiskFull(_)), "{refused:?}");
    assert!(done > 0);

    let v = store.view().unwrap();
    let wanted: Vec<String> = (0..done).map(|n| format!("full-{n}")).collect();
    assert_eq!(v.favorites().unwrap().tracks, wanted, "a half change");
    assert_eq!(v.playlists().unwrap().len(), done);
    assert_eq!(v.track_count().unwrap(), done);
    assert!(v.ratings().unwrap().is_empty());
    let last = v.track(&wanted[done - 1]).unwrap();
    assert_eq!(last.unwrap().lyrics.unwrap().len(), 15_000);
    assert_eq!(v.damaged(), 0);
    drop(v);

    // room again, without opening it again
    let mut c = store.change().unwrap();
    c.remove_track("full-0").unwrap();
    c.remove_playlist("full-0").unwrap();
    c.commit().unwrap();
    let mut c = store.change().unwrap();
    c.set_rating("full-1", 5).unwrap();
    c.commit().unwrap();
    same(&store.view().unwrap().ratings().unwrap().len(), &1);
}
