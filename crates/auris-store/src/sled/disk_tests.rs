//! A disk whose free space the test gives.

use std::io::Error;

use super::*;
use crate::Store;
use crate::contract::Folder;
use crate::sled::SledStore;
use crate::sled::pictures::INDEX_DIR;

const PLENTY: u64 = 10 * LOW_FREE_BYTES;

#[test]
fn only_unfinished_snapshots_are_removed_956() {
    let dir = Folder::new();
    let names = ["snap.0A", "snap.0B.generating", "db", "x.generating"];
    for name in names {
        std::fs::write(dir.0.join(name), b"x").unwrap();
    }
    remove_half_snapshots(&dir.0);
    let left = names.map(|n| dir.0.join(n).exists());
    assert_eq!(left, [true, false, true, true]);
}

#[test]
fn a_change_goes_on_if_the_free_space_is_unknown_956() {
    let disk = Disk::new(Path::new("x"), Box::new(|| None));
    assert_eq!(disk.check(u64::MAX), Ok(()));
    assert!(disk.unknown.is_completed());
}

#[test]
fn the_room_left_goes_down_in_steps_956() {
    assert_eq!(room_in(0), Room::Full);
    assert_eq!(room_in(MIN_FREE_BYTES - 1), Room::Full);
    assert_eq!(room_in(MIN_FREE_BYTES), Room::Low);
    assert_eq!(room_in(MIN_FREE_BYTES * 3 / 2), Room::Low);
    assert_eq!(room_in(LOW_FREE_BYTES - 1), Room::Low);
    assert_eq!(room_in(LOW_FREE_BYTES), Room::Enough);
}

#[test]
fn an_error_of_the_disk_keeps_its_kind_956() {
    let told = |kind, text: &str| error(Error::new(kind, text).into());
    assert!(matches!(
        told(ErrorKind::StorageFull, "x"),
        StoreError::DiskFull(_)
    ));
    assert!(matches!(
        told(ErrorKind::PermissionDenied, "x"),
        StoreError::ReadOnly(_)
    ));
    assert!(matches!(told(ErrorKind::NotFound, "x"), StoreError::Io(_)));
    let locked = "could not acquire lock on \"library/db\": Os { code: 33 }";
    assert!(matches!(
        told(ErrorKind::Other, locked),
        StoreError::Busy(_)
    ));
}

#[test]
fn the_log_says_each_step_once_956() {
    use Room::{Enough, Full, Low};
    let mut told = Enough;
    let said = [
        Enough, Low, Low, Full, Full, Low, Full, Enough, Enough, Full, Enough,
    ]
    .map(|room| news(&mut told, room));
    let expected = [
        None,
        Some(Low),
        None,
        Some(Full),
        None,
        // around the limit, nothing new
        None,
        None,
        Some(Enough),
        None,
        Some(Full),
        Some(Enough),
    ];
    assert_eq!(said, expected);
}

#[test]
fn the_reserve_is_kept_only_with_plenty_of_room_956() {
    let dir = Folder::new();
    let reserve = dir.0.join(RESERVE);
    Disk::new(&dir.0, Box::new(|| Some(LOW_FREE_BYTES - 1))).keep_reserve();
    assert!(!reserve.exists());
    Disk::new(&dir.0, Box::new(|| Some(PLENTY))).keep_reserve();
    let size = std::fs::metadata(&reserve).unwrap().len();
    assert_eq!(size, RESERVE_BYTES as u64);
}

#[test]
fn a_start_on_a_full_disk_uses_the_reserve_956() {
    let dir = Folder::new();
    let reserve = dir.0.join(RESERVE);
    let half = dir.0.join("snap.0B.generating");
    let error = |kind| -> sled::Result<()> { Err(Error::new(kind, "x").into()) };
    // fails like sled as long as the reserve takes the room
    let full = || {
        assert!(!half.exists());
        if reserve.exists() {
            std::fs::write(&half, b"x").unwrap();
            return error(ErrorKind::StorageFull);
        }
        Ok(())
    };

    std::fs::write(&reserve, b"x").unwrap();
    open_with(&dir.0, full).unwrap();
    assert!(!reserve.exists());

    // any other error leaves it, and without one the error is the one of sled
    std::fs::write(&reserve, b"x").unwrap();
    assert!(open_with(&dir.0, || error(ErrorKind::PermissionDenied)).is_err());
    assert!(reserve.exists());
    std::fs::remove_file(&reserve).unwrap();
    assert!(open_with(&dir.0, || error(ErrorKind::StorageFull)).is_err());
}

#[test]
fn the_free_space_is_read_from_the_folder_itself_1121() {
    let dir = std::env::temp_dir();
    let read = available_bytes(&dir).expect("free space of the temporary folder");
    let same = fs2::available_space(&dir).unwrap();
    // others write on this disk between the two readings
    assert!(read.abs_diff(same) < 1_000_000_000, "{read} {same}");
    // a folder that is not there has no reading, not the one of the volume
    // that its path names
    assert_eq!(available_bytes(&dir.join("auris-not-there-1121")), None);

    // past the 260 characters at which Windows stops by default
    let base = dir.join(format!("auris-long-1121-{}", std::process::id()));
    let long = (0..8).fold(base.clone(), |path, _| path.join("d".repeat(40)));
    std::fs::create_dir_all(&long).unwrap();
    let read = available_bytes(&long);
    std::fs::remove_dir_all(&base).unwrap();
    assert!(read.is_some(), "no reading of a long path");
}

#[test]
fn a_flush_that_never_ends_is_an_error_935() {
    let (_never, wait) = mpsc::channel::<()>();
    let stuck = move || {
        let _ = wait.recv();
        Ok(())
    };
    let long = Duration::from_secs(60);
    assert!(within(Duration::from_millis(50), stuck).is_err());
    assert!(within(long, || Ok(())).is_ok());
    assert!(within(long, || Err(StoreError::Io("x".into()))).is_err());
    assert!(within(long, || panic!("simulated")).is_err());
}

/// Nor is it seen by a view, whenever it was opened.
#[test]
fn a_change_that_is_not_on_disk_is_undone_1160() {
    let folder = Folder::new();
    let db = open_db(&folder.0.join(INDEX_DIR)).unwrap();
    let store = SledStore::on(db.clone(), &folder.0, None).unwrap();
    // the file to sync is not there
    let broken = SledStore::on(db, &folder.0.join("gone"), Some(Box::new(|| None))).unwrap();
    let mut c = store.change().unwrap();
    c.set_rating("a", 1).unwrap();
    c.set_rating("b", 2).unwrap();
    c.set_bio("a", "before").unwrap();
    c.commit().unwrap();

    let change = |store: &SledStore| {
        let mut c = store.change().unwrap();
        c.set_rating("a", 5).unwrap();
        c.set_rating("b", 0).unwrap();
        c.set_rating("c", 3).unwrap();
        c.set_bio("a", "after").unwrap();
        c.commit()
    };
    let content = |v: &dyn crate::View| (v.ratings().unwrap(), v.bio("a").unwrap());
    let before = content(&*store.view().unwrap());
    std::thread::scope(|s| {
        // open from before the change to after its end
        let (seen, was_seen) = mpsc::channel();
        let (done, was_done) = mpsc::channel();
        let (broken, before) = (&broken, &before);
        s.spawn(move || {
            let v = broken.view().unwrap();
            seen.send(()).unwrap();
            was_done.recv().unwrap();
            assert_eq!(content(&*v), *before);
        });
        was_seen.recv().unwrap();
        change(broken).unwrap_err();
        done.send(()).unwrap();
    });
    assert_eq!(content(&*store.view().unwrap()), before);
    change(&store).unwrap();
    let ratings = [("a".to_string(), 5), ("c".to_string(), 3)].into();
    let after = (ratings, Some("after".to_string()));
    assert_eq!(content(&*store.view().unwrap()), after);
}

#[test]
fn room_is_enough_from_the_exact_size_935() {
    assert!(room(Some(9), 10).is_err());
    assert!(room(Some(10), 10).is_ok());
    // a file system that does not tell must not block the migration for ever
    assert!(room(None, 10).is_ok());
}
