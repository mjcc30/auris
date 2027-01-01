use std::fs::File;
use std::sync::mpsc;

use auris_core::FavKind;

use super::*;
use crate::contract::{self, Folder};

fn open_with(settings: Settings) -> impl Fn(&Path) -> Result<Box<dyn Store>> {
    move |dir| Ok(Box::new(SqliteStore::open(dir, settings)?))
}

/// Without the shared memory, as on a full disk: a folder takes its name.
fn open_alone(dir: &Path) -> Result<Box<dyn Store>> {
    std::fs::create_dir_all(dir.join(format!("{FILE}-shm"))).unwrap();
    let store = SqliteStore::open(dir, SETTINGS)?;
    assert!(store.readers.is_none());
    Ok(Box::new(store))
}

#[test]
fn contract() {
    contract::suite(&open_sqlite);
}

#[test]
fn contract_with_one_connection() {
    contract::suite(&open_alone);
}

/// Checkpoints often, so that kills fall inside them.
const BUSY: Settings = Settings {
    checkpoint_pages: 64,
    ..SETTINGS
};

#[test]
fn kills() {
    contract::kills(&open_with(BUSY), "sqlite::tests::kills", 20);
}

#[test]
#[ignore = "long"]
fn many_kills() {
    contract::kills(&open_with(BUSY), "sqlite::tests::many_kills", 200);
}

#[test]
#[ignore = "long"]
fn many_kills_with_one_connection() {
    let name = "sqlite::tests::many_kills_with_one_connection";
    contract::kills(&open_alone, name, 200);
}

#[test]
fn damages() {
    contract::damages(&open_sqlite, FILE, 20);
}

#[test]
#[ignore = "long"]
fn many_damages() {
    contract::damages(&open_sqlite, FILE, 1000);
}

#[test]
fn full_disk() {
    let folder = Folder::new();
    let small = Settings {
        max_pages: 400,
        ..SETTINGS
    };
    contract::full(&*open_with(small)(&folder.0).unwrap());
}

/// `AURIS_STORE_DIR` is on a disk of its own, of 20 to 60 MB.
#[test]
#[ignore = "needs a small disk"]
fn full_disk_for_real() {
    let folder = Folder::new();
    let ballast = folder.0.join("ballast");
    std::fs::write(&ballast, vec![1; 8_000_000]).unwrap();
    let store = open_sqlite(&folder.0).unwrap();
    let mut n = 0;
    let refused = loop {
        n += 1;
        let mut c = store.change().unwrap();
        c.set_favorite(FavKind::Track, &n.to_string(), true)
            .unwrap();
        let text = "la ".repeat(5000);
        let written = c.set_bio(&n.to_string(), &text);
        if let Err(e) = written.and_then(|()| c.commit()) {
            break e;
        }
    };
    println!("change {n} refused: {refused:?}");
    assert!(matches!(refused, StoreError::DiskFull(_)));
    assert!(matches!(store.check_room(0), Err(StoreError::DiskFull(_))));
    drop(store);
    // nothing left, not one byte
    let mut rest = File::create(folder.0.join("rest")).unwrap();
    for size in [4096, 1] {
        while std::io::Write::write_all(&mut rest, &vec![1; size]).is_ok() {}
    }

    let confirmed = |store: &SqliteStore| {
        let v = crate::Store::view(store).unwrap();
        assert_eq!(v.favorites().unwrap().tracks.len(), n - 1);
        assert_eq!(v.bio(&(n - 1).to_string()).unwrap().unwrap().len(), 15_000);
        assert_eq!(v.bio(&n.to_string()).unwrap(), None);
    };
    let store = SqliteStore::open(&folder.0, SETTINGS).unwrap();
    let connections = store.readers.as_ref().map_or(1, |_| 3);
    println!("disk still full: opens with {connections} connections");
    confirmed(&store);
    drop(store);
    drop(rest);
    std::fs::remove_file(folder.0.join("rest")).unwrap();
    std::fs::remove_file(ballast).unwrap();
    let store = SqliteStore::open(&folder.0, SETTINGS).unwrap();
    assert!(store.readers.is_some());
    confirmed(&store);
    let mut c = store.change().unwrap();
    c.set_rating("1", 5).unwrap();
    c.commit().unwrap();
}

/// `AURIS_STORE_CASES=1000x100,250x100` for other cases.
#[test]
#[ignore = "a measure"]
fn wait() {
    let named = std::env::var("AURIS_STORE_CASES");
    let named =
        named.unwrap_or("0x0,1000x100,250x100,100x100,4000x100,250x25,100000000x100".into());
    let cases: Vec<(u32, usize)> = named
        .split(',')
        .map(|case| case.split_once('x').expect("pages x batch"))
        .map(|(pages, batch)| (pages.parse().unwrap(), batch.parse().unwrap()))
        .collect();
    let open = |dir: &Path, checkpoint_pages| {
        let settings = Settings {
            checkpoint_pages,
            ..SETTINGS
        };
        open_with(settings)(dir).unwrap()
    };
    contract::wait(&open, &format!("{FILE}-wal"), &cases);
}

#[test]
fn a_commit_is_synced_and_the_settings_are_those_of_the_design() {
    let folder = Folder::new();
    let store = SqliteStore::open(&folder.0, SETTINGS).unwrap();
    let readers = store.readers.as_ref().unwrap();
    for (i, connection) in [&store.writer, &readers[0], &readers[1]].iter().enumerate() {
        let c = connection.lock().unwrap();
        let get = |name: &str| -> i64 { c.pragma_query_value(None, name, |r| r.get(0)).unwrap() };
        assert_eq!(get("synchronous"), 2, "FULL");
        assert_eq!(get("fullfsync"), 1);
        assert_eq!(get("wal_autocheckpoint"), 1000);
        assert_eq!(get("journal_size_limit"), 8_000_000);
        assert_eq!(get("cache_size"), -8000);
        assert_eq!(get("mmap_size"), 0);
        assert_eq!(get("page_size"), 4096);
        assert_eq!(get("query_only"), i64::from(i > 0));
        assert_eq!(get("busy_timeout"), 10_000, "short at the opening only");
        let mode: String = c
            .pragma_query_value(None, "journal_mode", |r| r.get(0))
            .unwrap();
        assert_eq!(mode, "wal");
    }
    // WAL-reset bug with several connections, fixed in 3.51.3
    assert!(rusqlite::version_number() >= 3_051_003);
}

/// On Linux SQLite then opens, reads, and refuses every write.
#[test]
fn without_the_shared_memory_what_a_killed_auris_left_is_still_changed() {
    let (killed, folder) = (Folder::new(), Folder::new());
    let store = open_sqlite(&killed.0).unwrap();
    let mut c = store.change().unwrap();
    c.set_rating("a", 5).unwrap();
    c.commit().unwrap();
    for file in [FILE, &format!("{FILE}-wal")] {
        std::fs::copy(killed.0.join(file), folder.0.join(file)).unwrap();
    }
    let store = open_alone(&folder.0).unwrap();
    let mut c = store.change().unwrap();
    c.set_rating("b", 4).unwrap();
    c.commit().unwrap();
    assert_eq!(store.view().unwrap().ratings().unwrap().len(), 2);
}

/// On a disk that refuses the locks of SQLite.
fn open_without_locks(dir: &Path) -> Result<Box<dyn Store>> {
    open_sqlite(&refusing::folder(dir))
}

#[test]
fn contract_without_locks() {
    contract::suite(&open_without_locks);
}

#[test]
fn kills_without_locks() {
    let name = "sqlite::tests::kills_without_locks";
    contract::kills(&open_without_locks, name, 20);
}

/// Without `LOCK` nothing would keep a second Auris away.
#[test]
fn without_any_lock_the_file_is_not_opened() {
    let folder = Folder::new();
    let dir = refusing::folder(&folder.0);
    let mut lock = lock_folder(&dir).unwrap();
    lock.held = false;
    let refused = SqliteStore::open_locked(&dir, SETTINGS, lock).err();
    assert!(
        matches!(&refused, Some(StoreError::Io(m)) if m.contains(FILE) && m.contains("locks")),
        "{refused:?}"
    );
}

/// Its lock is not taken for that of a disk that refuses them all.
#[test]
fn another_program_that_writes_is_waited_for_a_moment_then_named() {
    let folder = Folder::new();
    drop(open_sqlite(&folder.0).unwrap());
    let other = Connection::open(folder.0.join(FILE)).unwrap();
    other.execute_batch("BEGIN IMMEDIATE").unwrap();
    let started = std::time::Instant::now();
    let busy = open_sqlite(&folder.0).err();
    assert!(
        matches!(&busy, Some(StoreError::Busy(m)) if m.contains(FILE)),
        "{busy:?}"
    );
    assert!(started.elapsed() < Duration::from_secs(5));
    other.execute_batch("ROLLBACK").unwrap();
    drop(other);
    assert!(open_sqlite(&folder.0).is_ok());
}

/// Both would wait here for ever if a reader waited for a writer.
#[test]
fn a_reader_and_a_change_do_not_wait_for_each_other() {
    let folder = Folder::new();
    let store = open_sqlite(&folder.0).unwrap();
    let store = &*store;
    std::thread::scope(|s| {
        let long = store.long_view().unwrap();
        assert_eq!(long.track_count().unwrap(), 0);
        let (changing, change_open) = mpsc::channel();
        let (read, was_read) = mpsc::channel();
        s.spawn(move || {
            let mut c = store.change().unwrap();
            c.set_rating("a", 5).unwrap();
            changing.send(()).unwrap();
            was_read.recv().unwrap();
            c.commit().unwrap();
            changing.send(()).unwrap();
        });
        change_open.recv().unwrap();
        let other = s.spawn(|| store.view().unwrap().ratings().unwrap().len());
        assert_eq!(other.join().unwrap(), 0, "read during the change");
        read.send(()).unwrap();
        change_open.recv().unwrap();
        assert!(long.ratings().unwrap().is_empty(), "the view does not move");
        let other = s.spawn(|| store.view().unwrap().ratings().unwrap().len());
        assert_eq!(other.join().unwrap(), 1);
    });
}

#[test]
fn the_same_records_again_write_nothing() {
    let folder = Folder::new();
    let store = open_sqlite(&folder.0).unwrap();
    let mut t = auris_core::Track::new("src://music/1.flac".into(), "music".into());
    let mut write = |title: &str| {
        t.title = title.into();
        let mut c = store.change().unwrap();
        c.put_track(&t).unwrap();
        c.set_cover(&t.id, Some(&[1; 32])).unwrap();
        c.commit().unwrap();
        let wal = folder.0.join(format!("{FILE}-wal"));
        std::fs::metadata(wal).unwrap().len()
    };
    let size = write("one");
    assert_eq!(write("one"), size);
    assert!(write("two") > size);
}

#[test]
fn a_second_auris_is_refused_until_the_first_one_ends() {
    let folder = Folder::new();
    let first = open_sqlite(&folder.0).unwrap();
    let second = open_sqlite(&folder.0).err().unwrap();
    assert!(
        matches!(&second, StoreError::Busy(m) if m.contains(LOCK)),
        "{second}"
    );
    drop(first);
    assert!(open_sqlite(&folder.0).is_ok());
}

/// On Linux a program being started has a copy of every open file for a moment.
#[test]
fn a_program_being_started_does_not_keep_the_lock() {
    let folder = Folder::new();
    let store = SqliteStore::open(&folder.0, SETTINGS).unwrap();
    let _copy = store._lock.file.try_clone().unwrap();
    drop(store);
    assert!(open_sqlite(&folder.0).is_ok());
}

/// SQLite undoes the refused write only: the first one would be saved alone.
#[test]
fn a_refused_write_ends_the_change() {
    let folder = Folder::new();
    let store = SqliteStore::open(&folder.0, SETTINGS).unwrap();
    let refuse = "CREATE TEMP TRIGGER t BEFORE INSERT ON bios \
                  BEGIN SELECT RAISE(ABORT, 'refused'); END";
    store.writer.lock().unwrap().execute_batch(refuse).unwrap();
    let mut c = store.change().unwrap();
    c.set_rating("a", 5).unwrap();
    assert!(c.set_bio("a", "text").is_err());
    assert!(c.set_rating("b", 5).is_err());
    assert!(c.commit().is_err());
    assert!(store.view().unwrap().ratings().unwrap().is_empty());
}

#[test]
fn a_newer_file_is_reported_and_left_as_it_is() {
    let folder = Folder::new();
    drop(open_sqlite(&folder.0).unwrap());
    let path = folder.0.join(FILE);
    let c = Connection::open(&path).unwrap();
    c.pragma_update(None, "user_version", VERSION + 1).unwrap();
    drop(c);
    let before = std::fs::read(&path).unwrap();
    let refused = open_sqlite(&folder.0).err();
    assert_eq!(refused, Some(StoreError::NewerVersion(VERSION + 1)));
    assert_eq!(std::fs::read(&path).unwrap(), before);
}

#[test]
fn a_file_that_is_not_a_database_is_damaged() {
    let folder = Folder::new();
    std::fs::write(folder.0.join(FILE), "not a database, ".repeat(1000)).unwrap();
    let refused = open_sqlite(&folder.0).err();
    assert!(
        matches!(refused, Some(StoreError::Damaged(_))),
        "{refused:?}"
    );
}

/// The row and its checksum are good, yet a search by key would not find it.
#[test]
fn a_changed_bit_in_an_index_is_seen_at_the_opening() {
    let folder = Folder::new();
    let store = SqliteStore::open(&folder.0, SETTINGS).unwrap();
    let mut c = store.change().unwrap();
    c.set_rating("a rated track", 5).unwrap();
    c.commit().unwrap();
    let sql = "SELECT rootpage FROM sqlite_schema WHERE type='index' AND tbl_name='ratings'";
    let writer = store.writer.lock().unwrap();
    let page: u32 = writer.query_row(sql, [], |row| row.get(0)).unwrap();
    drop(writer);
    drop(store);

    let path = folder.0.join(FILE);
    let mut bytes = std::fs::read(&path).unwrap();
    let index = &mut bytes[(page as usize - 1) * 4096..][..4096];
    let key = b"a rated track";
    let at = index.windows(key.len()).position(|w| w == key).unwrap();
    index[at] ^= 1;
    std::fs::write(&path, bytes).unwrap();
    let refused = open_sqlite(&folder.0).err();
    assert!(
        matches!(refused, Some(StoreError::Damaged(_))),
        "{refused:?}"
    );
}

/// A damaged entry must not stop its owner from adding it again.
#[test]
fn a_damaged_record_is_told_then_written_again() {
    let folder = Folder::new();
    let store = SqliteStore::open(&folder.0, SETTINGS).unwrap();
    let mut c = store.change().unwrap();
    c.set_favorite(FavKind::Track, "a", true).unwrap();
    c.set_favorite(FavKind::Track, "b", true).unwrap();
    c.set_bio("a", "text").unwrap();
    let queue = r#"{"track_ids":[],"current":null,"position_ms":0,"changed_at":0,"changed_by":""}"#;
    c.set_app_queue(Some(&serde_json::from_str(queue).unwrap()))
        .unwrap();
    c.commit().unwrap();
    let damage = "UPDATE favorites SET crc=crc+1 WHERE id='a'; UPDATE bios SET text='wrong'; \
                  UPDATE app_queue SET crc=crc+1;";
    store.writer.lock().unwrap().execute_batch(damage).unwrap();

    let v = store.view().unwrap();
    assert_eq!(v.favorites().unwrap().tracks, ["b"]);
    assert_eq!(v.damaged(), 1);
    assert!(matches!(v.bio("a"), Err(StoreError::Damaged(_))));
    assert!(v.user_data().unwrap().app_queue.is_none());
    assert_eq!(v.damaged(), 3, "the favorite again, and the queue");
    drop(v);
    let mut c = store.change().unwrap();
    assert!(c.set_favorite(FavKind::Track, "a", true).unwrap());
    c.set_bio("a", "text").unwrap();
    c.commit().unwrap();
    let v = store.view().unwrap();
    assert_eq!(v.favorites().unwrap().tracks, ["b", "a"]);
    assert_eq!(v.bio("a").unwrap().as_deref(), Some("text"));
    assert_eq!(v.damaged(), 0);
}

#[test]
fn a_damaged_track_keeps_its_id() {
    let folder = Folder::new();
    let store = SqliteStore::open(&folder.0, SETTINGS).unwrap();
    contract::damaged_track(&store, |id| {
        let sql = "UPDATE tracks SET data=x'7B' WHERE id=?";
        assert_eq!(store.writer.lock().unwrap().execute(sql, [id]), Ok(1));
    });
}

#[test]
fn a_nearly_full_disk_is_said_before_a_long_work() {
    let folder = Folder::new();
    assert_eq!(open_sqlite(&folder.0).unwrap().check_room(0), Ok(()));
    let more_than_any_disk = Settings {
        min_free_bytes: 9_000_000_000_000_000_000,
        ..SETTINGS
    };
    let store = open_with(more_than_any_disk)(&folder.0).unwrap();
    let refused = store.check_room(0);
    let wanted = "MB free, 9000000000000 MB needed";
    assert!(matches!(&refused, Err(StoreError::DiskFull(m)) if m.contains(wanted)));
}

#[test]
fn an_error_of_sqlite_keeps_its_kind() {
    let kind = |code| {
        let failure = rusqlite::ffi::Error::new(code);
        error(rusqlite::Error::SqliteFailure(failure, None))
    };
    assert!(matches!(
        kind(rusqlite::ffi::SQLITE_BUSY),
        StoreError::Busy(_)
    ));
    assert!(matches!(
        kind(rusqlite::ffi::SQLITE_READONLY),
        StoreError::ReadOnly(_)
    ));
    assert!(matches!(
        kind(rusqlite::ffi::SQLITE_IOERR),
        StoreError::Io(_)
    ));
}

/// Nothing of the library is left in the file, and what sled had beside it goes.
#[test]
fn a_reset_leaves_an_empty_library_to_the_next_start() {
    let folder = Folder::new();
    let store = open_sqlite(&folder.0).unwrap();
    let text = "a secret of the user ".repeat(5000);
    let mut c = store.change().unwrap();
    c.set_bio("björk", &text).unwrap();
    c.set_favorite(FavKind::Track, "t1", true).unwrap();
    c.commit().unwrap();
    let old = folder.0.join("library");
    std::fs::create_dir_all(old.join("blobs")).unwrap();
    std::fs::write(old.join("db"), "old").unwrap();
    std::fs::create_dir(folder.0.join("library-convert")).unwrap();

    store.reset().unwrap();
    let empty = |store: &dyn Store| {
        let v = store.view().unwrap();
        assert!(v.favorites().unwrap().tracks.is_empty());
        assert_eq!(v.bio("björk").unwrap(), None);
    };
    empty(&*store);
    assert!(!old.exists() && !folder.0.join("library-convert").exists());
    let busy = open_sqlite(&folder.0).err();
    assert!(matches!(busy, Some(StoreError::Busy(_))), "{busy:?}");
    drop(store);
    let bytes = std::fs::read(folder.0.join(FILE)).unwrap();
    let secret = b"a secret of the user";
    assert!(!bytes.windows(secret.len()).any(|w| w == secret));
    assert!(bytes.len() < text.len() * 2, "{} bytes", bytes.len());
    empty(&*open_sqlite(&folder.0).unwrap());
}
