use std::sync::atomic::{AtomicBool, Ordering};

use auris_core::FavKind;

use super::user::sample;
use super::{album, same, track};
use crate::{Store, StoreError, View};

pub(super) fn dropped(store: &dyn Store) {
    let mut c = store.change().unwrap();
    c.replace_all(&sample()).unwrap();
    c.set_cover("t1", Some(&[1; 32])).unwrap();
    c.commit().unwrap();

    let mut c = store.change().unwrap();
    c.remove_track("t1").unwrap();
    c.put_track(&track("t9", "src://music/9.flac", "a", "b"))
        .unwrap();
    c.set_cover("t1", None).unwrap();
    c.replace_all(&Default::default()).unwrap();
    assert_eq!(c.track_count().unwrap(), 2);
    drop(c);

    let v = store.view().unwrap();
    same(&v.user_data().unwrap(), &sample());
    assert!(v.track("t9").unwrap().is_none());
    assert_eq!(v.cover("t1").unwrap(), Some([1; 32]));
    drop(v);

    // a panic is a drop too, and the store still answers
    let panicked = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        let mut c = store.change().unwrap();
        c.remove_track("t1").unwrap();
        panic!("simulated panic in a change");
    }));
    assert!(panicked.is_err());
    let mut c = store.change().unwrap();
    assert!(c.track("t1").unwrap().is_some());
    c.set_favorite(FavKind::Track, "after", true).unwrap();
    c.commit().unwrap();
}

/// It would wait for itself for ever, on some disks only: refused everywhere.
pub(super) fn one_handle_per_thread(store: &dyn Store) {
    let busy = |second: Option<StoreError>| matches!(second, Some(StoreError::Busy(_)));
    let v = store.view().unwrap();
    assert!(busy(store.view().err()));
    assert!(busy(store.long_view().err()));
    assert!(busy(store.change().err()));
    drop(v);
    let c = store.change().unwrap();
    assert!(busy(store.view().err()));
    assert!(busy(store.change().err()));
    drop(c);
    drop(store.change().unwrap());
    assert!(store.view().is_ok());
}

/// The number that a change gives to every record it writes.
fn numbers(v: &dyn View) -> [Option<String>; 4] {
    let favorites = v.favorites().unwrap();
    [
        v.track("t").unwrap().map(|t| t.title),
        v.album_by_key("k").unwrap().map(|a| a.title),
        favorites.tracks.first().cloned(),
        v.match_choice("m").unwrap(),
    ]
}

/// Views taken while changes follow each other.
pub(super) fn no_half_change(store: &dyn Store) {
    const CHANGES: u32 = 150;
    let done = AtomicBool::new(false);
    std::thread::scope(|s| {
        let read = |long: bool| {
            let (mut last, mut seen) = (0, 0);
            while !done.load(Ordering::Relaxed) {
                let v = match long {
                    true => store.long_view().unwrap(),
                    false => store.view().unwrap(),
                };
                let first = numbers(&*v);
                assert!(first.iter().all(|n| *n == first[0]), "half: {first:?}");
                assert_eq!(numbers(&*v), first, "a view does not move");
                let n = first[0].as_ref().map_or(0, |n| n.parse().unwrap());
                assert!(n >= last, "{n} after {last}");
                (last, seen) = (n, seen + 1);
            }
            seen
        };
        let readers = [s.spawn(move || read(false)), s.spawn(move || read(true))];
        // the readers must end even if this fails
        let written = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            for n in 1..=CHANGES {
                let name = n.to_string();
                let mut c = store.change().unwrap();
                let mut t = track("t", &format!("src://music/{n}"), "a", "b");
                t.title.clone_from(&name);
                c.put_track(&t).unwrap();
                c.put_album("k", &album("a", "", &name)).unwrap();
                for old in c.favorites().unwrap().tracks {
                    c.set_favorite(FavKind::Track, &old, false).unwrap();
                }
                c.set_favorite(FavKind::Track, &name, true).unwrap();
                c.set_match_choice("m", Some(&name)).unwrap();
                c.commit().unwrap();
            }
        }));
        done.store(true, Ordering::Relaxed);
        for reader in readers {
            assert!(reader.join().unwrap() > 0, "a reader saw nothing");
        }
        written.unwrap();
    });
}
