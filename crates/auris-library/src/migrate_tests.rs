//! Migration of an index that holds its pictures, stopped at every step.

use std::path::PathBuf;

use auris_core::Track;
use auris_sources::SourcesManager;

use super::*;
use crate::Library;

const TRACKS: usize = 24;
const COVER_BYTES: usize = 150_000;

struct Old {
    root: PathBuf,
    playlist: String,
}

impl Drop for Old {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.root);
    }
}

fn uri(n: usize) -> String {
    format!("src://s/{n:02}.flac")
}

/// The picture of a track: one per album of 6.
fn picture(n: usize) -> Vec<u8> {
    let album = (n / 6) as u8;
    (0..COVER_BYTES).map(|i| album ^ (i % 251) as u8).collect()
}

fn library(root: &Path) -> Library {
    let sources = Arc::new(SourcesManager::new(Vec::new()).unwrap());
    // the previous library of the test may still be closing
    retry(|| Library::open(root, sources.clone())).unwrap()
}

/// Puts the pictures back where an Auris older than #935 stores them.
fn store_as_before_935(root: &Path, ids: &[(usize, String)]) {
    let db = retry(|| open_db(&root.join(INDEX_DIR))).unwrap();
    let covers = db.open_tree(TREE_COVERS).unwrap();
    for (n, id) in ids {
        covers.insert(id, picture(*n)).unwrap();
    }
    db.flush().unwrap();
}

fn old_index(tag: &str) -> Old {
    let root = std::env::temp_dir().join(format!("auris-migrate-{tag}-{}", uuid::Uuid::new_v4()));
    let lib = library(&root);
    let mut ids = Vec::new();
    for n in 0..TRACKS {
        let mut t = Track::new(uri(n), "s".into());
        t.has_cover = true;
        t.finalize_keys();
        lib.upsert_track(&t).unwrap();
        ids.push((n, t.id));
    }
    let list = ids.iter().map(|(_, id)| id.clone()).collect();
    let playlist = lib.create_playlist("Mine", list).unwrap().id;
    lib.bio_set("alpha", "A band.").unwrap();
    lib.loudness_set(&ids[0].1, -14.0).unwrap();
    drop(lib);
    // unknown to an older Auris
    let db = retry(|| open_db(&root.join(INDEX_DIR))).unwrap();
    assert!(db.drop_tree("cover_refs").unwrap());
    drop(db);
    store_as_before_935(&root, &ids);
    Old { root, playlist }
}

impl Old {
    fn dir(&self, name: &str) -> PathBuf {
        self.root.join(name)
    }

    fn store(&self) -> CoverStore {
        self.store_with(0)
    }

    fn store_with(&self, needed: u64) -> CoverStore {
        let db = retry(|| open_index(&self.root, needed)).unwrap();
        let store = auris_store::sled_on(db.clone(), &self.root, Some(Box::new(|| None)));
        let db = crate::disk::Index::new(db, &self.root.join(INDEX_DIR), Box::new(|| None));
        CoverStore::open(&self.root, &db, store.unwrap().into()).unwrap()
    }

    /// Everything the index held before the pictures left it.
    fn assert_index_whole(&self, lib: &Library) {
        assert_eq!(lib.track_count(), TRACKS);
        assert_eq!(lib.playlist(&self.playlist).unwrap().1.len(), TRACKS);
        assert_eq!(lib.bio_get("alpha").as_deref(), Some("A band."));
        assert_eq!(lib.loudness_count(), 1);
    }

    fn assert_covers(&self, lib: &Library) {
        for n in 0..TRACKS {
            let id = lib.get_by_uri(&uri(n)).unwrap().id;
            assert!(lib.cover(&id).as_deref() == Some(&picture(n)[..]), "{n}");
        }
        let files = std::fs::read_dir(self.dir(crate::covers::COVERS_DIR)).unwrap();
        assert_eq!(files.count(), TRACKS / 6);
    }

    /// Opens the library, waits for the end of the migration, checks it all.
    fn assert_migrates(&self) {
        let lib = library(&self.root);
        self.assert_index_whole(&lib);
        self.wait_moved();
        self.assert_covers(&lib);
        self.assert_index_whole(&lib);
        assert!(!self.dir(COPY_DIR).exists());
        assert!(lib.db.open_tree(TREE_COVERS).unwrap().is_empty());
    }

    fn wait_moved(&self) {
        for _ in 0..600 {
            if !self.dir(OLD_DIR).exists() {
                return;
            }
            std::thread::sleep(Duration::from_millis(50));
        }
        panic!("library-old still there");
    }
}

#[test]
fn an_old_index_is_migrated_whole_935() {
    let old = old_index("whole");
    old.assert_migrates();
    let index: u64 = std::fs::read_dir(old.dir(INDEX_DIR))
        .unwrap()
        .map(|e| e.unwrap())
        .filter(|e| e.file_name() != crate::disk::RESERVE)
        .map(|e| e.metadata().unwrap().len())
        .sum();
    assert!(index < COVER_BYTES as u64 * 10, "{index} bytes");
    assert_eq!(
        std::fs::read_dir(old.dir(INDEX_DIR).join("blobs"))
            .unwrap()
            .count(),
        0
    );
    // nothing left to do at the next start
    old.assert_migrates();
}

#[test]
fn a_migration_stopped_between_two_batches_resumes_935() {
    let old = old_index("batches");
    let store = old.store();
    assert!(old.dir(OLD_DIR).exists());
    // a replaced cover during the migration is newer than the old index
    let first = {
        let tracks = store.db.open_tree(TREE_TRACKS).unwrap();
        tracks.iter().keys().last().unwrap().unwrap()
    };
    let first = std::str::from_utf8(&first).unwrap().to_string();
    store.put(&first, b"newer").unwrap();

    let count = |s: &CoverStore| s.db.open_tree("cover_refs").unwrap().len();
    assert!(move_batch(&old.dir(OLD_DIR), &store, 5 * COVER_BYTES).unwrap());
    assert_eq!(count(&store), 6, "5 moved, 1 stored");
    drop(store);

    let store = old.store();
    assert!(move_batch(&old.dir(OLD_DIR), &store, 5 * COVER_BYTES).unwrap());
    assert_eq!(count(&store), 11, "the next 5, not the same");
    assert_eq!(store.get(&first).as_deref(), Some(&b"newer"[..]));
    // the end puts the right picture back so that all can be compared
    let n = (0..TRACKS)
        .find(|n| {
            let id = store.db.open_tree("by_uri").unwrap().get(uri(*n)).unwrap();
            crate::dec::<String>(&id.unwrap()).unwrap() == first
        })
        .unwrap();
    store.put(&first, &picture(n)).unwrap();
    drop(store);
    old.assert_migrates();
}

#[test]
fn a_kill_around_the_renames_loses_nothing_935() {
    // during the copy: an unfinished `library-new`
    let old = old_index("copy");
    std::fs::create_dir_all(old.dir(COPY_DIR)).unwrap();
    std::fs::write(old.dir(COPY_DIR).join("db"), b"partial").unwrap();
    old.assert_migrates();

    // between the two renames: no `library`
    let old = old_index("renames");
    let db = open_db(&old.dir(INDEX_DIR)).unwrap();
    copy_index(&db, &old.dir(COPY_DIR)).unwrap();
    drop(db);
    retry(|| std::fs::rename(old.dir(INDEX_DIR), old.dir(OLD_DIR))).unwrap();
    old.assert_migrates();

    // `library` lost with no copy: the old one still has everything
    let old = old_index("only-old");
    std::fs::rename(old.dir(INDEX_DIR), old.dir(OLD_DIR)).unwrap();
    old.assert_migrates();

    // while `library-old` was being deleted: not read again
    let old = old_index("deletion");
    let store = old.store();
    while move_batch(&old.dir(OLD_DIR), &store, COVER_BYTES).unwrap() {}
    drop(store);
    retry(|| std::fs::remove_file(old.dir(OLD_DIR).join("db"))).unwrap();
    old.assert_migrates();
}

#[test]
fn covers_that_cannot_be_moved_are_still_served_935() {
    let old = old_index("blocked");
    // a file where the copy goes: neither removed nor opened as a folder
    std::fs::write(old.dir(COPY_DIR), b"").unwrap();
    let lib = library(&old.root);
    old.assert_index_whole(&lib);
    for n in 0..TRACKS {
        let id = lib.get_by_uri(&uri(n)).unwrap().id;
        assert!(lib.has_cover_stored(&id));
        assert!(lib.cover(&id).as_deref() == Some(&picture(n)[..]));
    }
    let id = lib.get_by_uri(&uri(0)).unwrap().id;
    assert_eq!(lib.purge_source("s").unwrap(), TRACKS);
    assert!(!lib.has_cover_stored(&id));
    drop(lib);
}

#[test]
fn an_index_used_again_by_an_older_auris_is_migrated_again_935() {
    let old = old_index("rollback");
    old.assert_migrates();
    let lib = library(&old.root);
    let ids: Vec<_> = (0..TRACKS)
        .map(|n| (n, lib.get_by_uri(&uri(n)).unwrap().id))
        .collect();
    drop(lib);
    store_as_before_935(&old.root, &ids);
    std::fs::remove_dir_all(old.dir(crate::covers::COVERS_DIR)).unwrap();
    let store = old.store();
    for (_, id) in &ids {
        store.forget(id).unwrap();
    }
    drop(store);
    old.assert_migrates();
}

/// Damages the last picture written in `library-old`.
fn damage(old: &Old, how: impl Fn(&Path)) {
    drop(old.store());
    // opened twice, sled trusts its snapshot instead of reading everything
    drop(retry(|| open_db(&old.dir(OLD_DIR))).unwrap());
    let lsn = |p: &PathBuf| p.file_name()?.to_str()?.parse::<i64>().ok();
    let last = std::fs::read_dir(old.dir(OLD_DIR).join("blobs"))
        .unwrap()
        .map(|e| e.unwrap().path())
        .max_by_key(lsn);
    how(&last.unwrap());
}

#[test]
fn a_lost_picture_does_not_stop_the_others_935() {
    let old = old_index("lost");
    damage(&old, |blob| std::fs::remove_file(blob).unwrap());
    let lib = library(&old.root);
    old.wait_moved();
    old.assert_index_whole(&lib);
    let mut kept = 0;
    for n in 0..TRACKS {
        let id = lib.get_by_uri(&uri(n)).unwrap().id;
        if let Some(cover) = lib.cover(&id) {
            assert!(cover == picture(n));
            kept += 1;
        }
    }
    // sled stores several pictures per page: more than one can be lost
    assert!((1..TRACKS).contains(&kept), "{kept} covers kept");
}

/// sled then refuses to open the whole database.
#[test]
fn a_damaged_old_index_costs_covers_not_tracks_935() {
    let old = old_index("damaged");
    damage(&old, |blob| std::fs::write(blob, b"damaged").unwrap());
    let store = old.store();
    assert!(open_db(&old.dir(OLD_DIR)).is_err());
    drop(store);
    let lib = library(&old.root);
    old.assert_index_whole(&lib);
    let id = lib.get_by_uri(&uri(0)).unwrap().id;
    assert_eq!(lib.cover(&id), None);
    lib.put_cover(&id, b"read again by a scan").unwrap();
    assert!(lib.has_cover_stored(&id));
}

#[test]
fn an_old_index_that_kills_the_server_is_left_alone_935() {
    let old = old_index("tries");
    let store = old.store();
    let progress = store.db.open_tree(TREE_MIGRATION).unwrap();
    for _ in 1..MAX_TRIES {
        start_try(&store, &progress).unwrap();
    }
    assert!(move_batch(&old.dir(OLD_DIR), &store, COVER_BYTES).unwrap());
    assert_eq!(progress.get(TRIES).unwrap(), None, "a batch that ends");
    // no batch is running: a stop leaves the deaths of earlier starts
    progress.insert(TRIES, &[2]).unwrap();
    stop_counting(&store).unwrap();
    assert_eq!(progress.get(TRIES).unwrap().unwrap(), [2]);
    drop((progress, store));

    let store = old.store();
    let progress = store.db.open_tree(TREE_MIGRATION).unwrap();
    for _ in 2..MAX_TRIES {
        start_try(&store, &progress).unwrap();
    }
    assert!(move_batch(&old.dir(OLD_DIR), &store, COVER_BYTES).is_err());
    assert!(old.dir(OLD_DIR).exists());
}

/// Leaves in the middle of a batch; the deaths counted at the next start.
fn leave_during_a_batch(old: &Old, stop: bool) -> u8 {
    let store = old.store();
    let progress = store.db.open_tree(TREE_MIGRATION).unwrap();
    start_try(&store, &progress).unwrap();
    if stop {
        stop_counting(&store).unwrap();
        // the thread goes on until the process ends
        start_try(&store, &progress).unwrap();
    }
    drop((progress, store));
    let store = old.store();
    let progress = store.db.open_tree(TREE_MIGRATION).unwrap();
    progress.get(TRIES).unwrap().map_or(0, |v| v[0])
}

#[test]
fn a_normal_stop_during_a_batch_is_not_a_death_935() {
    let old = old_index("stop");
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
    assert!(move_batch(&old.dir(OLD_DIR), &store, COVER_BYTES).is_err());
    stop_counting(&store).unwrap();
    assert!(move_batch(&old.dir(OLD_DIR), &store, COVER_BYTES).is_err());
}

#[test]
fn the_flush_of_a_normal_stop_uncounts_the_batch_935() {
    let old = old_index("stop-flush");
    old.assert_migrates();
    let lib = library(&old.root);
    let progress = lib.db.open_tree(TREE_MIGRATION).unwrap();
    start_try(&lib.covers, &progress).unwrap();
    assert_eq!(progress.get(TRIES).unwrap().unwrap(), [1]);
    lib.flush().unwrap();
    assert_eq!(progress.get(TRIES).unwrap().unwrap(), [0]);
}

#[test]
fn a_full_disk_stops_the_migration_until_the_next_start_935() {
    let old = old_index("full");
    let store = old.store();
    let covers = old.dir(crate::covers::COVERS_DIR);
    std::fs::remove_dir_all(&covers).unwrap();
    std::fs::write(&covers, b"no folder to write to").unwrap();
    assert!(move_batch(&old.dir(OLD_DIR), &store, COVER_BYTES).is_err());
    drop(store);
    std::fs::remove_file(&covers).unwrap();
    old.assert_migrates();
}

#[test]
fn a_nearly_full_disk_does_not_start_the_migration_935() {
    let old = old_index("no-room");
    // left by a kill during an earlier copy
    std::fs::create_dir_all(old.dir(COPY_DIR)).unwrap();
    let store = old.store_with(u64::MAX);
    assert!(!old.dir(COPY_DIR).exists());
    assert!(!old.dir(OLD_DIR).exists());
    let by_uri = store.db.open_tree("by_uri").unwrap();
    for n in 0..TRACKS {
        let id = crate::dec::<String>(&by_uri.get(uri(n)).unwrap().unwrap()).unwrap();
        assert!(store.get(&id).as_deref() == Some(&picture(n)[..]), "{n}");
    }
    // one write is enough for sled to move its segments and fill the disk
    let refs = || store.db.tree_names().iter().any(|t| t == b"cover_refs");
    assert!(!refs());
    let id = crate::dec::<String>(&by_uri.get(uri(0)).unwrap().unwrap()).unwrap();
    store.forget(&id).unwrap();
    assert!(!store.has(&id) && !refs());
    store.put(&id, &picture(0)).unwrap();
    assert!(store.get(&id).as_deref() == Some(&picture(0)[..]));
    drop((by_uri, store));
    old.assert_migrates();
}

#[test]
fn a_disk_that_fills_up_stops_the_migration_before_a_batch_935() {
    let old = old_index("room-lost");
    let store = old.store();
    assert!(move_batch(&old.dir(OLD_DIR), &store, COVER_BYTES).unwrap());
    let moved = || store.db.open_tree("cover_refs").unwrap().len();
    let before = moved();
    let err = move_batch(&old.dir(OLD_DIR), &store, usize::MAX).unwrap_err();
    assert!(err.to_string().contains("free some space"), "{err}");
    assert_eq!(moved(), before);
    let progress = store.db.open_tree(TREE_MIGRATION).unwrap();
    assert_eq!(progress.get(TRIES).unwrap(), None, "not a death");
    drop((progress, store));
    old.assert_migrates();
}

/// Any write of sled can destroy the index of a full disk.
#[test]
fn a_batch_without_room_writes_nothing_935() {
    let old = old_index("room-first");
    let store = old.store();
    let started = || store.db.tree_names().iter().any(|t| *t == TREE_MIGRATION);
    assert!(move_batch(&old.dir(OLD_DIR), &store, usize::MAX).is_err());
    stop_counting(&store).unwrap();
    assert!(!started());

    // all moved: deleting `library-old` is what gives the room back
    while move_batch(&old.dir(OLD_DIR), &store, COVER_BYTES).unwrap() {}
    assert!(!move_batch(&old.dir(OLD_DIR), &store, usize::MAX).unwrap());
}

/// With less room than its 370 MB, a library of 16,000 tracks would start the
/// move, then pause and hide the covers not moved yet.
#[test]
fn a_large_library_has_room_for_the_whole_move_935() {
    let err = room(Some(400_000_000), COPY_FREE_BYTES).unwrap_err();
    assert!(err.to_string().contains("512 MB needed"), "{err}");
    assert!(room(Some(512_000_000), COPY_FREE_BYTES).is_ok());
}

#[test]
fn room_is_enough_from_the_exact_size_935() {
    assert!(room(Some(9), 10).is_err());
    assert!(room(Some(10), 10).is_ok());
    // a file system that does not tell must not block the migration for ever
    assert!(room(None, 10).is_ok());
}

/// sled stores a value of this size in a file of its own.
#[test]
fn a_long_value_is_copied_with_the_index_935() {
    let old = old_index("long");
    let long = "A band. ".repeat(40_000);
    let db = retry(|| open_db(&old.dir(INDEX_DIR))).unwrap();
    let bios = db.open_tree("bios").unwrap();
    bios.insert("beta", long.as_bytes()).unwrap();
    drop((bios, db));
    let lib = library(&old.root);
    old.wait_moved();
    let blobs = std::fs::read_dir(old.dir(INDEX_DIR).join("blobs")).unwrap();
    assert_eq!(blobs.count(), 1);
    assert!(lib.bio_get("beta").as_deref() == Some(&long[..]));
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
