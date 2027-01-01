//! Migration of an index that holds its pictures, stopped at every step. The
//! whole library does it in `tests/older_index.rs` of `auris-library`.

use std::cell::RefCell;
use std::collections::BTreeMap;
use std::path::PathBuf;

use auris_core::Track;

use super::*;
use crate::Store;
use crate::contract::Folder;
use crate::sled::{BIOS, COVER_REFS};

const TRACKS: usize = 24;
const COVER_BYTES: usize = 150_000;

struct Old {
    root: Folder,
    /// What the library would put in files.
    kept: RefCell<BTreeMap<String, Vec<u8>>>,
}

fn id(n: usize) -> String {
    format!("t{n:02}")
}

/// The picture of a track: one per album of 6.
fn picture(n: usize) -> Vec<u8> {
    let album = (n / 6) as u8;
    (0..COVER_BYTES).map(|i| album ^ (i % 251) as u8).collect()
}

fn commit(store: &SledStore, write: impl Fn(&mut dyn crate::Change)) {
    let mut c = store.change().unwrap();
    write(&mut *c);
    c.commit().unwrap();
}

/// An index as an Auris older than #935 stores it.
fn old_index() -> Old {
    let old = Old {
        root: Folder::new(),
        kept: RefCell::default(),
    };
    let store = old.store();
    commit(&store, |c| {
        for n in 0..TRACKS {
            let mut t = Track::new(format!("src://s/{n:02}.flac"), "s".into());
            t.id = id(n);
            c.put_track(&t).unwrap();
        }
        c.set_rating("t00", 4).unwrap();
        c.set_bio("alpha", "A band.").unwrap();
        // in a file of its own
        c.set_bio("beta", &"A band. ".repeat(40_000)).unwrap();
    });
    drop(store);
    let db = retry(|| open_db(&old.dir(INDEX_DIR))).unwrap();
    // unknown to an older Auris
    assert!(db.drop_tree(COVER_REFS).unwrap());
    let covers = db.open_tree(OLD_COVERS).unwrap();
    for n in 0..TRACKS {
        covers.insert(id(n), picture(n)).unwrap();
    }
    db.flush().unwrap();
    old
}

impl Old {
    fn dir(&self, name: &str) -> PathBuf {
        self.root.0.join(name)
    }

    fn store(&self) -> SledStore {
        self.store_with(0)
    }

    fn store_with(&self, needed: u64) -> SledStore {
        let db = retry(|| open_index(&self.root.0, needed)).unwrap();
        SledStore::on(db, &self.root.0, Some(Box::new(|| None))).unwrap()
    }

    fn batch(&self, store: &SledStore, max_bytes: usize) -> Result<bool> {
        store.move_batch(max_bytes, &mut |some| self.keep(store, some))
    }

    /// As the library: a picture stored since then wins.
    fn keep(&self, store: &SledStore, some: &[(String, Vec<u8>)]) -> Result<()> {
        let mut c = store.change()?;
        for (id, bytes) in some {
            if c.cover(id)?.is_none() {
                c.set_cover(id, Some(&[bytes[0]; 32]))?;
                self.kept.borrow_mut().insert(id.clone(), bytes.clone());
            }
        }
        c.commit()
    }

    /// Everything the index held before the pictures left it.
    fn assert_index_whole(&self, store: &SledStore) {
        let v = store.view().unwrap();
        assert_eq!(v.track_count().unwrap(), TRACKS);
        assert_eq!(v.ratings().unwrap().len(), 1);
        assert_eq!(v.bio("alpha").unwrap().as_deref(), Some("A band."));
        assert_eq!(v.bio("beta").unwrap().unwrap().len(), 320_000);
    }

    /// Moves what is left, and checks it all.
    fn assert_migrates(&self) {
        let store = self.store();
        self.assert_index_whole(&store);
        while store
            .move_some(&mut |some| self.keep(&store, some))
            .unwrap()
        {}
        assert!(!self.dir(OLD_DIR).exists() && !self.dir(COPY_DIR).exists());
        let kept = self.kept.borrow();
        for n in 0..TRACKS {
            assert!(kept[&id(n)] == picture(n), "{n}");
            assert!(store.picture(&id(n)).unwrap().is_none());
        }
        self.assert_index_whole(&store);
    }
}

#[test]
fn an_old_index_is_migrated_whole_935() {
    let old = old_index();
    old.assert_migrates();
    // nothing left to do at the next start
    old.assert_migrates();
}

#[test]
fn a_migration_stopped_between_two_batches_resumes_935() {
    let old = old_index();
    let store = old.store();
    assert!(old.dir(OLD_DIR).exists());
    // a replaced cover during the migration is newer than the old index
    let last = id(TRACKS - 1);
    commit(&store, |c| c.set_cover(&last, Some(&[9; 32])).unwrap());
    let moved = || old.kept.borrow().len();
    assert!(old.batch(&store, 5 * COVER_BYTES).unwrap());
    assert_eq!(moved(), 5);
    drop(store);

    let store = old.store();
    assert!(old.batch(&store, 5 * COVER_BYTES).unwrap());
    assert_eq!(moved(), 10, "the next 5, not the same");
    while old.batch(&store, 5 * COVER_BYTES).unwrap() {}
    assert_eq!(moved(), TRACKS - 1);
    assert_eq!(store.view().unwrap().cover(&last).unwrap(), Some([9; 32]));
}

#[test]
fn a_kill_around_the_renames_loses_nothing_935() {
    // during the copy: an unfinished `library-new`
    let old = old_index();
    std::fs::create_dir_all(old.dir(COPY_DIR)).unwrap();
    std::fs::write(old.dir(COPY_DIR).join("db"), b"partial").unwrap();
    old.assert_migrates();

    // between the two renames: no `library`
    let old = old_index();
    let db = retry(|| open_db(&old.dir(INDEX_DIR))).unwrap();
    copy_index(&db, &old.dir(COPY_DIR)).unwrap();
    drop(db);
    retry(|| std::fs::rename(old.dir(INDEX_DIR), old.dir(OLD_DIR))).unwrap();
    old.assert_migrates();

    // while `library-old` was being deleted: not read again
    let old = old_index();
    let store = old.store();
    while old.batch(&store, COVER_BYTES).unwrap() {}
    drop(store);
    retry(|| std::fs::remove_file(old.dir(OLD_DIR).join("db"))).unwrap();
    old.assert_migrates();
}

#[test]
fn an_old_index_that_kills_the_server_is_left_alone_935() {
    let old = old_index();
    let store = old.store();
    let progress = store.shared.progress().unwrap();
    for _ in 1..MAX_TRIES {
        store.start_try(&progress).unwrap();
    }
    assert!(old.batch(&store, COVER_BYTES).unwrap());
    assert_eq!(progress.get(TRIES).unwrap(), None, "a batch that ends");
    // no batch is running: a stop leaves the deaths of earlier starts
    progress.insert(TRIES, &[2]).unwrap();
    store.stop().unwrap();
    assert_eq!(progress.get(TRIES).unwrap().unwrap(), [2]);
    drop((progress, store));

    let store = old.store();
    let progress = store.shared.progress().unwrap();
    for _ in 2..MAX_TRIES {
        store.start_try(&progress).unwrap();
    }
    assert!(store.move_some(&mut |_| Ok(())).is_err());
    assert!(old.dir(OLD_DIR).exists());
}

/// Leaves in the middle of a batch; the deaths counted at the next start.
fn leave_during_a_batch(old: &Old, stop: bool) -> u8 {
    let store = old.store();
    let progress = store.shared.progress().unwrap();
    store.start_try(&progress).unwrap();
    if stop {
        store.stop().unwrap();
        // the thread goes on until the process ends
        store.start_try(&progress).unwrap();
    }
    drop((progress, store));
    tries(&old.store().shared.progress().unwrap()).unwrap()
}

#[test]
fn a_normal_stop_during_a_batch_is_not_a_death_935() {
    let old = old_index();
    for _ in 0..=MAX_TRIES {
        assert_eq!(leave_during_a_batch(&old, true), 0);
    }
    assert_eq!(leave_during_a_batch(&old, false), 1);
    assert_eq!(leave_during_a_batch(&old, true), 1, "a death still counts");
    for deaths in 2..=MAX_TRIES {
        assert_eq!(leave_during_a_batch(&old, false), deaths);
    }
    // given up: a stop must not let the deaths start again
    let store = old.store();
    assert!(old.batch(&store, COVER_BYTES).is_err());
    store.stop().unwrap();
    assert!(old.batch(&store, COVER_BYTES).is_err());
}

#[test]
fn a_picture_that_cannot_be_kept_is_given_again_at_the_next_start_935() {
    let old = old_index();
    let store = old.store();
    let refused = store.move_some(&mut |_| Err(StoreError::DiskFull("x".into())));
    assert_eq!(refused, Err(StoreError::DiskFull("x".into())));
    drop(store);
    old.assert_migrates();
}

#[test]
fn a_nearly_full_disk_does_not_start_the_migration_935() {
    let old = old_index();
    // left by a kill during an earlier copy
    std::fs::create_dir_all(old.dir(COPY_DIR)).unwrap();
    let store = old.store_with(u64::MAX);
    assert!(!old.dir(COPY_DIR).exists() && !old.dir(OLD_DIR).exists());
    for n in 0..TRACKS {
        let found = store.picture(&id(n)).unwrap();
        assert!(found.as_deref() == Some(&picture(n)[..]), "{n}");
    }
    assert!(!store.move_some(&mut |_| panic!("nothing waits")).unwrap());
    // one write is enough for sled to move its segments and fill the disk
    let refs = || {
        store
            .shared
            .db
            .tree_names()
            .iter()
            .any(|t| *t == COVER_REFS)
    };
    assert!(!refs());
    assert!(store.view().unwrap().covers().unwrap().is_empty() && !refs());
    // a file that has lost its picture since
    commit(&store, |c| c.set_cover("t00", None).unwrap());
    assert!(store.picture("t00").unwrap().is_none() && !refs());
    commit(&store, |c| c.set_cover("t00", Some(&[1; 32])).unwrap());
    assert_eq!(store.view().unwrap().cover("t00").unwrap(), Some([1; 32]));
}

#[test]
fn a_disk_that_fills_up_stops_the_migration_before_a_batch_935() {
    let old = old_index();
    let store = old.store();
    assert!(old.batch(&store, COVER_BYTES).unwrap());
    let before = old.kept.borrow().len();
    let err = old.batch(&store, usize::MAX).unwrap_err();
    assert!(err.to_string().contains("free some space"), "{err}");
    assert_eq!(old.kept.borrow().len(), before);
    let progress = store.shared.progress().unwrap();
    assert_eq!(progress.get(TRIES).unwrap(), None, "not a death");
    drop((progress, store));
    old.assert_migrates();
}

/// Any write of sled can destroy the index of a full disk.
#[test]
fn a_batch_without_room_writes_nothing_935() {
    let old = old_index();
    let store = old.store();
    let started = || store.shared.db.tree_names().iter().any(|t| *t == MIGRATION);
    assert!(old.batch(&store, usize::MAX).is_err());
    store.stop().unwrap();
    assert!(!started());

    // all moved: deleting `library-old` is what gives the room back
    while old.batch(&store, COVER_BYTES).unwrap() {}
    assert!(!old.batch(&store, usize::MAX).unwrap());
}

/// With less room than its 370 MB, a library of 16,000 tracks would start the
/// move, then pause and hide the covers not moved yet.
#[test]
fn a_large_library_has_room_for_the_whole_move_935() {
    let err = room(Some(400_000_000), COPY_FREE_BYTES).unwrap_err();
    assert!(err.to_string().contains("512 MB needed"), "{err}");
    assert!(room(Some(512_000_000), COPY_FREE_BYTES).is_ok());
}

/// sled stores a value of this size in a file of its own.
#[test]
fn a_long_value_is_copied_with_the_index_935() {
    let old = old_index();
    let store = old.store();
    let bios = store.shared.db.open_tree(BIOS).unwrap();
    assert_eq!(bios.len(), 2);
    let blobs = std::fs::read_dir(old.dir(INDEX_DIR).join("blobs")).unwrap();
    assert_eq!(blobs.count(), 1, "no picture left");
}

#[test]
fn only_a_lost_picture_is_skipped_935() {
    let io = |kind: ErrorKind| sled::Error::Io(kind.into());
    assert!(is_damage(&sled::Error::Corruption { at: None, bt: () }));
    assert!(is_damage(&io(ErrorKind::NotFound)));
    assert!(is_damage(&io(ErrorKind::UnexpectedEof)));
    assert!(!is_damage(&io(ErrorKind::TimedOut)));
    assert!(!is_damage(&sled::Error::ReportableBug("x".into())));
}
