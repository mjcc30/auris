//! Each folder is opened once: the tests damage and open copies of it, as sled
//! can keep the lock of a folder for a moment after it is closed (#1121).

use std::collections::BTreeMap;

use super::*;
use crate::sled::disk::open_db;

type Content = BTreeMap<Vec<u8>, Vec<u8>>;

struct Folder(PathBuf);

impl Drop for Folder {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn folder() -> Folder {
    let name = format!("auris-snapshot-1160-{}", uuid::Uuid::new_v4());
    let dir = std::env::temp_dir().join(name);
    std::fs::create_dir_all(dir.join("blobs")).unwrap();
    Folder(dir)
}

impl Folder {
    /// Opens the index, gives it to `f`, and closes it.
    fn open<T>(&self, f: impl FnOnce(&sled::Db) -> T) -> T {
        f(&open_db(&self.0).unwrap())
    }

    /// A copy, once sled has let go of the folder.
    fn copy(&self) -> Folder {
        let copy = folder();
        for sub in [".", "blobs"] {
            for entry in std::fs::read_dir(self.0.join(sub)).unwrap().flatten() {
                if entry.path().is_dir() {
                    continue;
                }
                let to = copy.0.join(sub).join(entry.file_name());
                let done = (0..200).any(|_| {
                    std::fs::copy(entry.path(), &to).is_ok() || {
                        std::thread::sleep(std::time::Duration::from_millis(25));
                        false
                    }
                });
                assert!(done, "{:?} is still locked", entry.path());
            }
        }
        copy
    }

    fn names(&self, start: &str) -> Vec<String> {
        let entries = std::fs::read_dir(&self.0).unwrap().flatten();
        let names = entries.map(|e| e.file_name().into_string().unwrap());
        let mut names: Vec<String> = names.filter(|n| n.starts_with(start)).collect();
        names.sort();
        names
    }

    /// The only snapshot of an index that was closed.
    fn snapshot(&self) -> PathBuf {
        let names = self.names("snap.");
        assert_eq!(names.len(), 1, "{names:?}");
        self.0.join(&names[0])
    }
}

fn content(db: &sled::Db) -> Content {
    db.iter()
        .map(|entry| entry.unwrap())
        .map(|(k, v)| (k.to_vec(), v.to_vec()))
        .collect()
}

/// Bytes that differ from one record and one round to the next.
fn value(n: u32, round: u32) -> Vec<u8> {
    let len = 200 + (n * 7 + round * 131) % 900;
    (0..len).map(|i| (n + round * 31 + i) as u8).collect()
}

/// Rewrites a part of the records, removes some and adds others, over several
/// segments of the file, so that sled moves pages and uses segments again.
fn churn(db: &sled::Db, rounds: std::ops::Range<u32>) {
    for round in rounds {
        for n in (0..3000).filter(|n| (n + round) % 3 != 0) {
            db.insert(n.to_be_bytes(), value(n, round)).unwrap();
        }
        for n in (0..3000).filter(|n| (n + round) % 11 == 0) {
            db.remove(n.to_be_bytes()).unwrap();
        }
        db.flush().unwrap();
    }
}

/// A closed index with its snapshot, and what is in it.
fn index() -> (Folder, Content) {
    let first = folder();
    let wanted = first.open(|db| {
        churn(db, 0..3);
        content(db)
    });
    // sled writes the snapshot of the log when it opens it
    let second = first.copy();
    assert_eq!(second.open(content), wanted);
    (second.copy(), wanted)
}

type Damage = fn(&mut Vec<u8>);
const DAMAGES: [(&str, Damage); 6] = [
    ("empty", |b| b.clear()),
    ("too short", |b| b.truncate(12)),
    ("cut", |b| b.truncate(b.len() / 2)),
    ("changed", |b| {
        let middle = b.len() / 2;
        b[middle] ^= 0xFF;
    }),
    ("wrong sum", |b| *b.last_mut().unwrap() ^= 1),
    ("zeroed", |b| b.fill(0)),
];

fn damage(snapshot: &Path, how: Damage) -> Vec<u8> {
    let mut bytes = std::fs::read(snapshot).unwrap();
    how(&mut bytes);
    std::fs::write(snapshot, &bytes).unwrap();
    bytes
}

#[test]
fn an_index_with_a_damaged_snapshot_opens_whole_1160() {
    let (whole, wanted) = index();
    for (name, how) in DAMAGES {
        let f = whole.copy();
        let snapshot = f.snapshot();
        let damaged = damage(&snapshot, how);
        assert!(f.open(content) == wanted, "{name}: content lost");
        // kept as it was, under a name that sled does not read
        let aside = f.names("damaged-");
        let was = snapshot.file_name().unwrap().to_str().unwrap();
        assert_eq!(aside, [format!("damaged-1-{was}")], "{name}");
        assert_eq!(std::fs::read(f.0.join(&aside[0])).unwrap(), damaged);
        assert!(is_whole(&std::fs::read(f.snapshot()).unwrap()), "{name}");
    }
}

#[test]
fn a_healthy_snapshot_saves_a_damaged_index_1160() {
    let (f, wanted) = index();
    let healthy = std::fs::read(f.snapshot()).unwrap();
    set_aside_damaged(&f.0);
    assert_eq!(std::fs::read(f.snapshot()).unwrap(), healthy);
    // cut at its end: from the log alone, sled panics at most tries
    let db = std::fs::OpenOptions::new().write(true).open(f.0.join("db"));
    let db = db.unwrap();
    db.set_len(db.metadata().unwrap().len() - 1).unwrap();
    drop(db);
    assert!(f.open(content) == wanted);
    assert!(f.names("damaged-").is_empty());
}

/// sled removes the previous snapshot after each new one, unless it cannot.
/// From an old one it reads the rest in its log: nothing old comes back.
#[test]
fn an_older_snapshot_does_not_bring_old_content_back_1160() {
    let (first, before) = index();
    let old = first.snapshot();
    let second = first.copy();
    let wanted = second.open(|db| {
        churn(db, 3..12);
        content(db)
    });
    assert!(wanted != before);
    let third = second.copy();
    assert!(third.open(content) == wanted);

    let f = third.copy();
    let new = f.snapshot();
    let left = f.0.join(old.file_name().unwrap());
    std::fs::copy(&old, &left).unwrap();
    assert!(left < new);
    damage(&new, DAMAGES[3].1);
    let end = f.copy();
    assert!(end.open(content) == wanted, "from the older snapshot");
    assert_eq!(end.names("damaged-").len(), 1);

    // both damaged: from the log alone
    damage(&left, DAMAGES[0].1);
    assert!(f.open(content) == wanted, "from the log");
    assert_eq!(f.names("damaged-").len(), 2);
}

#[test]
fn only_the_damaged_snapshots_change_name_1160() {
    let f = folder();
    let write = |name: &str, bytes: &[u8]| std::fs::write(f.0.join(name), bytes).unwrap();
    let mut whole = b"content\x07\0\0\0\0\0\0\0".to_vec();
    whole.extend(crc32(b"content").to_le_bytes());

    // the newest is healthy: sled does not read the others
    write("snap.0A", b"bad");
    write("snap.0B", &whole);
    write("db", b"bad");
    set_aside_damaged(&f.0);
    assert_eq!(f.names(""), ["blobs", "db", "snap.0A", "snap.0B"]);

    // an earlier one with the same name is kept
    write("damaged-1-snap.0C", b"earlier");
    write("snap.0C", b"bad");
    set_aside_damaged(&f.0);
    assert_eq!(f.names("snap."), ["snap.0A", "snap.0B"]);
    let earlier = std::fs::read(f.0.join("damaged-1-snap.0C")).unwrap();
    assert_eq!(earlier, b"earlier");
    let bad = std::fs::read(f.0.join("damaged-2-snap.0C")).unwrap();
    assert_eq!(bad, b"bad");

    // one that cannot be read stays, and stops nothing
    std::fs::create_dir(f.0.join("snap.0D")).unwrap();
    set_aside_damaged(&f.0);
    assert!(f.0.join("snap.0D").exists());
    set_aside_damaged(&f.0.join("not there"));
}
