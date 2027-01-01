//! Reads a damaged index around what is damaged, for a conversion: sled stops at
//! the first page it cannot read, and never says where the next one starts.

use std::ops::Bound;

use auris_core::contain;
use sled::{IVec, Tree};

use super::error;
use crate::{Result, StoreError};

/// How often a part that cannot be read is cut in two to find what is readable
/// inside. With 10, a tree costs at most 2000 more searches.
const DEPTH: u32 = 10;

/// Takes the key and the value of a record.
type Give<'a> = &'a mut dyn FnMut(&[u8], &[u8]) -> Result<()>;

/// What sled does, without the end of Auris if it panics. Damage is an answer:
/// any other error of sled on a copy that was just written is one too.
pub(super) fn read<T>(f: impl FnOnce() -> sled::Result<T>) -> Result<T> {
    match contain(f) {
        Ok(done) => done.map_err(|e| StoreError::Damaged(error(e).to_string())),
        Err(_) => Err(StoreError::Damaged("sled stopped".into())),
    }
}

/// Gives every record that can be read, in no particular order. `false` if a part
/// of the tree could not be read.
pub(super) fn each(tree: &Tree, f: Give) -> Result<bool> {
    between(tree, None, None, DEPTH, f)
}

/// The records after `low` and before `high`.
fn between(
    tree: &Tree,
    mut low: Option<IVec>,
    mut high: Option<IVec>,
    depth: u32,
    f: Give,
) -> Result<bool> {
    // from both ends to what cannot be read
    for forward in [true, false] {
        let from = low.as_deref().map_or(Bound::Unbounded, Bound::Excluded);
        let to = high.as_deref().map_or(Bound::Unbounded, Bound::Excluded);
        let Ok(mut records) = read(|| Ok(tree.range::<&[u8], _>((from, to)))) else {
            break;
        };
        loop {
            let next = read(|| {
                let next = match forward {
                    true => records.next(),
                    false => records.next_back(),
                };
                next.transpose()
            });
            match next {
                Ok(None) => return Ok(true),
                Ok(Some((key, value))) => {
                    f(&key, &value)?;
                    *(if forward { &mut low } else { &mut high }) = Some(key);
                }
                Err(_) => break,
            }
        }
    }
    let middle = middle(low.as_deref(), high.as_deref()).filter(|_| depth > 0);
    if let Some(middle) = middle {
        between(tree, low, Some(middle.clone()), depth - 1, f)?;
        if let Some(value) = read(|| tree.get(&middle)).ok().flatten() {
            f(&middle, &value)?;
        }
        between(tree, Some(middle), high, depth - 1, f)?;
    }
    Ok(false)
}

/// A key about half way, `None` if they are too close.
fn middle(low: Option<&[u8]>, high: Option<&[u8]>) -> Option<IVec> {
    let low = low.unwrap_or_default();
    let same = high.map_or(0, |high| {
        low.iter().zip(high).take_while(|(a, b)| a == b).count()
    });
    let number = |key: &[u8]| {
        let mut bytes = [0; 8];
        for (to, from) in bytes.iter_mut().zip(key.iter().skip(same)) {
            *to = *from;
        }
        u64::from_be_bytes(bytes)
    };
    let (a, b) = (number(low), high.map_or(u64::MAX, number));
    let middle = a + b.checked_sub(a)? / 2;
    (middle > a).then(|| [&low[..same], &middle.to_be_bytes()].concat().into())
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeSet;
    use std::path::Path;

    use auris_core::Track;

    use super::*;
    use crate::contract::{Folder, Rng, setting};
    use crate::files::{lock, retry};
    use crate::sled::SledStore;
    use crate::{Kept, Store};

    const TRACKS: usize = 3000;

    fn copy(from: &Path, to: &Path) {
        std::fs::create_dir_all(to.join("blobs")).unwrap();
        for entry in std::fs::read_dir(from).unwrap().flatten() {
            if entry.path().is_file() {
                retry(|| std::fs::copy(entry.path(), to.join(entry.file_name()))).unwrap();
            }
        }
    }

    /// Each time another 4 KB of the file are lost.
    #[test]
    fn what_is_around_the_damage_is_read() {
        let whole = Folder::new();
        let store = SledStore::copy(&whole.0).unwrap();
        for some in 0..TRACKS / 500 {
            let mut c = store.change().unwrap();
            for n in some * 500..(some + 1) * 500 {
                let mut t = Track::new(format!("src://s/{n:05}.flac"), "s".into());
                t.id = format!("{:016x}", Rng(n as u64).next());
                c.put_track(&t).unwrap();
            }
            c.commit().unwrap();
        }
        drop(store);
        // sled writes the snapshot of the log when it opens it
        drop(retry(|| SledStore::copy(&whole.0)).unwrap());
        let mut r = Rng(setting("AURIS_STORE_SEED", 1));
        let (mut opened, mut around) = (0, 0);
        for _ in 0..setting("AURIS_STORE_DAMAGES", 10) {
            let folder = Folder::new();
            let index = folder.0.join("library");
            copy(&whole.0.join("library"), &index);
            let mut db = std::fs::read(index.join("db")).unwrap();
            let used = db.iter().rposition(|b| *b != 0).unwrap();
            let at = r.below(used as u64) as usize;
            db[at..(at + 4096).min(used)].fill(0xA5);
            std::fs::write(index.join("db"), db).unwrap();
            // some damages stop sled at the start
            let Ok(Ok(store)) = contain(|| SledStore::copy(&folder.0)) else {
                continue;
            };
            let v = store.long_view().unwrap();
            let (read, lost) = (v.track_count().unwrap(), v.lost().unwrap().len());
            assert!(read >= TRACKS * 9 / 10, "{read} tracks, damage at {at}");
            // a page of addresses hides what it has: then only the records are left
            assert!(read + lost == TRACKS || v.damaged() > 0, "damage at {at}");
            opened += 1;
            around += usize::from(lost > 0 && v.damaged() > 0);
        }
        println!("{opened} opened, {around} with lost records");
        assert!(around > 0);
    }

    /// Reading from both ends stops at the first part that is lost.
    #[test]
    fn what_is_between_two_damages_is_read() {
        let folder = Folder::new();
        let store = SledStore::copy(&folder.0).unwrap();
        let mut c = store.change().unwrap();
        // over a quarter of a segment of sled: each page is in a file of its own
        for n in 0..100 {
            let key = format!("k{n:02} ");
            c.set_bio(key.trim(), &key.repeat(35_000)).unwrap();
        }
        c.commit().unwrap();
        drop(store);
        // sled writes the snapshot of the log when it opens it
        drop(retry(|| SledStore::copy(&folder.0)).unwrap());
        let library = folder.0.join("library");
        drop(retry(|| lock(&library.join("db"))).unwrap());
        for file in std::fs::read_dir(library.join("blobs")).unwrap().flatten() {
            let page = std::fs::read(file.path()).unwrap();
            let page = String::from_utf8_lossy(&page);
            if page.contains("k30 k30") || page.contains("k70 k70") {
                std::fs::remove_file(file.path()).unwrap();
            }
        }
        let store = retry(|| SledStore::copy(&folder.0)).unwrap();
        let v = store.long_view().unwrap();
        let mut read = BTreeSet::new();
        v.each_kept(&mut |kept| {
            if let Kept::Bio(key, _) = kept {
                read.insert(key.to_string());
            }
        })
        .unwrap();
        let has = |key: &str| read.contains(key);
        assert!(!has("k30") && !has("k70"), "{read:?}");
        assert!(has("k00") && has("k50") && has("k99"), "{read:?}");
        assert_eq!(v.damaged(), 1);
    }

    #[test]
    fn a_middle_is_between_two_keys() {
        let keys: [&[u8]; 7] = [b"", b"\x01", b"a", b"a/b", b"a/c", b"a/c/long name", b"b"];
        for (i, low) in keys.iter().enumerate() {
            for high in &keys[i + 1..] {
                let middle = middle(Some(low), Some(high)).unwrap();
                assert!(**low < *middle && *middle < **high, "{low:?} {high:?}");
            }
            assert!(**low < *middle(Some(low), None).unwrap());
        }
        assert_eq!(middle(Some(b"a"), Some(b"a")), None);
    }
}
