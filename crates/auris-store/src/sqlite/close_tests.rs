//! A conversion moves the file alone: what is only in its log would be lost.

use super::*;
use crate::contract::Folder;

/// A library with a rating, and another program that has its file.
fn used_by(folder: &Folder, doing: &str) -> (SqliteStore, Connection) {
    let store = SqliteStore::open(&folder.0, SETTINGS).unwrap();
    let writer = store.writer.lock_or_recover();
    writer.busy_timeout(Duration::ZERO).unwrap();
    drop(writer);
    let other = Connection::open(folder.0.join(FILE)).unwrap();
    other.execute_batch(doing).unwrap();
    (store, other)
}

fn rate(store: &SqliteStore) {
    let mut c = store.change().unwrap();
    c.set_rating("t", 4).unwrap();
    c.commit().unwrap();
}

#[test]
fn a_closed_file_has_everything() {
    let (folder, moved) = (Folder::new(), Folder::new());
    let store = SqliteStore::open(&folder.0, SETTINGS).unwrap();
    rate(&store);
    store.close().unwrap();
    std::fs::rename(folder.0.join(FILE), moved.0.join(FILE)).unwrap();
    let store = SqliteStore::open(&moved.0, SETTINGS).unwrap();
    assert_eq!(store.view().unwrap().ratings().unwrap()["t"], 4);
}

#[test]
fn a_file_that_is_not_whole_is_not_closed_without_a_word() {
    let refused = |closed: Result<()>| {
        let why = format!("{closed:?}");
        assert!(why.contains("library.sqlite-wal not emptied"), "{why}");
    };
    // a backup reads what was there before the rating
    let folder = Folder::new();
    let (store, backup) = used_by(&folder, "BEGIN; SELECT count(*) FROM ratings");
    rate(&store);
    refused(store.close());
    drop(backup);

    // the log is empty, and the other program is about to write in it
    let folder = Folder::new();
    let doing = "PRAGMA wal_checkpoint(TRUNCATE); BEGIN IMMEDIATE";
    let (store, writes) = used_by(&folder, doing);
    refused(store.close());
    drop(writes);

    // SQLite has emptied its log, and there is one all the same
    let (folder, other) = (Folder::new(), Folder::new());
    let mut store = SqliteStore::open(&folder.0, SETTINGS).unwrap();
    std::fs::write(other.0.join(SQLITE_LOG[0]), "records").unwrap();
    store.dir.clone_from(&other.0);
    refused(store.close());
}
