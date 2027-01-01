//! A view or a change. Both read the trees through an overlay:
//! - a change keeps its writes there until `commit`, which writes them together;
//! - a view finds there what the changes made since it was opened have replaced.
//!
//! So a view never moves, and neither of them waits for the other.

use std::cell::{Cell, RefCell};
use std::collections::HashMap;
use std::ops::Bound;
use std::sync::MutexGuard;

use auris_core::MutexExt;
use serde::Serialize;
use serde::de::DeserializeOwned;
use sled::IVec;

use super::user::Lists;
use super::{Overlay, SledStore, error, salvage};
use crate::{Change, Result, StoreError, View};

pub(super) struct Access<'a> {
    store: &'a SledStore,
    over: Overlay,
    /// A disk error, or a record that could not be written.
    failed: Cell<bool>,
    damaged: Cell<usize>,
    /// Lists of the user that this change has changed: each is one value, not to
    /// be written at every entry.
    pub(super) lists: RefCell<Lists>,
    /// By tree of keys: the keys of each id, once they were asked for.
    pub(super) keys: RefCell<HashMap<&'static str, HashMap<String, Vec<String>>>>,
    /// See `SledStore::save`.
    pub(super) needs_more_room: bool,
    _writer: Option<MutexGuard<'a, ()>>,
    _holder: Holder<'a>,
}

/// The mark of this thread in `Shared::holders`.
struct Holder<'a>(&'a SledStore);

impl<'a> Holder<'a> {
    fn new(store: &'a SledStore, view: Option<Overlay>) -> Result<Self> {
        let mut holders = store.shared.holders.lock_or_recover();
        let thread = std::thread::current().id();
        if holders.contains_key(&thread) {
            let message = "this thread already has a view or a change";
            return Err(StoreError::Busy(message.into()));
        }
        holders.insert(thread, view);
        Ok(Holder(store))
    }
}

impl Drop for Holder<'_> {
    fn drop(&mut self) {
        let mut holders = self.0.shared.holders.lock_or_recover();
        holders.remove(&std::thread::current().id());
    }
}

impl<'a> Access<'a> {
    pub(super) fn view(store: &'a SledStore) -> Result<Self> {
        let over = Overlay::default();
        let holder = Holder::new(store, Some(over.clone()))?;
        Ok(Self::new(store, over, holder, None))
    }

    pub(super) fn change(store: &'a SledStore) -> Result<Self> {
        let holder = Holder::new(store, None)?;
        let writer = store.writer.lock_or_recover();
        Ok(Self::new(store, Overlay::default(), holder, Some(writer)))
    }

    fn new(
        store: &'a SledStore,
        over: Overlay,
        holder: Holder<'a>,
        writer: Option<MutexGuard<'a, ()>>,
    ) -> Self {
        Access {
            store,
            over,
            failed: Cell::new(false),
            damaged: Cell::new(0),
            lists: RefCell::default(),
            keys: RefCell::default(),
            needs_more_room: false,
            _writer: writer,
            _holder: holder,
        }
    }

    pub(super) fn get(&self, tree: &'static str, key: &str) -> Result<Option<IVec>> {
        // the tree first: a change writes the overlay of a view before the tree
        let stored = match self.refused(self.store.shared.tree(tree))? {
            Some(tree) if self.store.salvage => salvage::read(|| tree.get(key))?,
            Some(tree) => self.refused(tree.get(key).map_err(error))?,
            None => None,
        };
        let over = self.over.lock_or_recover();
        let replaced = over
            .get(tree)
            .and_then(|records| records.get(key.as_bytes()));
        Ok(replaced.cloned().unwrap_or(stored))
    }

    /// Every record whose key starts with `prefix`, in the order of the keys.
    /// Those that `f` finds damaged are left out and counted.
    pub(super) fn each(
        &self,
        name: &'static str,
        prefix: &str,
        f: &mut dyn FnMut(&str, &[u8]) -> Result<()>,
    ) -> Result<()> {
        let mut damaged = 0;
        let mut give = |key: &[u8], value: &[u8]| {
            let key = std::str::from_utf8(key).map_err(|e| StoreError::Damaged(e.to_string()));
            match key.and_then(|key| f(key, value)) {
                Err(StoreError::Damaged(_)) => damaged += 1,
                given => given?,
            }
            Result::Ok(())
        };
        let mut from = Bound::Included(IVec::from(prefix));
        let mut tree = self.refused(self.store.shared.tree(name))?;
        if let Some(tree) = tree.take_if(|_| self.store.salvage) {
            // whoever converts asks for whole trees, and changes none of them
            if !salvage::each(&tree, &mut give)? {
                tracing::warn!("library: a part of {name} cannot be read");
                self.damaged.set(self.damaged.get() + 1);
            }
        }
        for entry in tree.iter().flat_map(|tree| tree.scan_prefix(prefix)) {
            let (key, value) = self.refused(entry.map_err(error))?;
            // what the overlay has before this key, and for it
            let (before, replaced) = {
                let over = self.over.lock_or_recover();
                match over.get(name) {
                    Some(records) => {
                        let until = (as_slice(&from), Bound::Excluded(&key[..]));
                        let before = records.range::<[u8], _>(until);
                        (present(before), records.get(&key[..]).cloned())
                    }
                    None => (Vec::new(), None),
                }
            };
            for (key, value) in before {
                give(&key, &value)?;
            }
            if let Some(value) = replaced.unwrap_or(Some(value)) {
                give(&key, &value)?;
            }
            from = Bound::Excluded(key);
        }
        let after = {
            let over = self.over.lock_or_recover();
            let until = (as_slice(&from), Bound::Unbounded);
            let records = over.get(name).into_iter();
            let after = records.flat_map(|records| records.range::<[u8], _>(until));
            present(after.take_while(|(key, _)| key.starts_with(prefix.as_bytes())))
        };
        for (key, value) in after {
            give(&key, &value)?;
        }
        if damaged > 0 {
            tracing::warn!("library: {damaged} damaged records in {name}");
            self.damaged.set(self.damaged.get() + damaged);
        }
        Ok(())
    }

    /// `None` for a damaged record, counted as `each` does.
    pub(super) fn or_left_out<T>(&self, found: Result<Option<T>>) -> Result<Option<T>> {
        match found {
            Err(StoreError::Damaged(e)) => {
                tracing::warn!("library: damaged record: {e}");
                self.damaged.set(self.damaged.get() + 1);
                Ok(None)
            }
            found => found,
        }
    }

    pub(super) fn record<T: DeserializeOwned>(
        &self,
        tree: &'static str,
        key: &str,
    ) -> Result<Option<T>> {
        let found = self.get(tree, key)?;
        let record = found.map(|value| json(&value)).transpose();
        record.map_err(|e| match e {
            StoreError::Damaged(e) => StoreError::Damaged(format!("{tree}: {e}")),
            e => e,
        })
    }

    pub(super) fn put(
        &mut self,
        tree: &'static str,
        key: &str,
        value: impl Into<IVec>,
    ) -> Result<()> {
        self.write(tree, key, Some(value.into()))
    }

    pub(super) fn put_record(
        &mut self,
        tree: &'static str,
        key: &str,
        record: &impl Serialize,
    ) -> Result<()> {
        let json = serde_json::to_vec(record).map_err(|e| StoreError::Io(e.to_string()));
        let json = self.refused(json)?;
        self.put(tree, key, json)
    }

    pub(super) fn remove(&mut self, tree: &'static str, key: &str) -> Result<()> {
        self.write(tree, key, None)
    }

    /// `false` if there was none: then nothing is written, not even on a full disk.
    pub(super) fn take(&mut self, tree: &'static str, key: &str) -> Result<bool> {
        let found = self.get(tree, key)?.is_some();
        if found {
            self.remove(tree, key)?;
        }
        Ok(found)
    }

    fn write(&mut self, tree: &'static str, key: &str, value: Option<IVec>) -> Result<()> {
        self.check()?;
        let mut over = self.over.lock_or_recover();
        let records = over.entry(tree).or_default();
        records.insert(key.as_bytes().to_vec(), value);
        Ok(())
    }

    fn refused<T>(&self, done: Result<T>) -> Result<T> {
        if done.is_err() {
            self.failed.set(true);
        }
        done
    }

    pub(super) fn check(&self) -> Result<()> {
        if self.failed.get() {
            let message = "a part of this change failed: nothing was changed";
            return Err(StoreError::Io(message.into()));
        }
        Ok(())
    }
}

impl View for Access<'_> {
    fn damaged(&self) -> usize {
        self.damaged.get()
    }
}

impl Change for Access<'_> {
    fn commit(mut self: Box<Self>) -> Result<()> {
        self.check()?;
        self.put_lists()?;
        let values = std::mem::take(&mut *self.over.lock_or_recover());
        if values.is_empty() {
            return Ok(());
        }
        self.store.save(values, self.needs_more_room)
    }
}

fn as_slice(bound: &Bound<IVec>) -> Bound<&[u8]> {
    match bound {
        Bound::Included(key) => Bound::Included(key),
        Bound::Excluded(key) => Bound::Excluded(key),
        Bound::Unbounded => Bound::Unbounded,
    }
}

/// The records of an overlay that are there.
fn present<'v>(
    records: impl Iterator<Item = (&'v Vec<u8>, &'v Option<IVec>)>,
) -> Vec<(Vec<u8>, IVec)> {
    let there = records.filter_map(|(key, value)| Some((key.clone(), value.clone()?)));
    there.collect()
}

pub(super) fn json<T: DeserializeOwned>(value: &[u8]) -> Result<T> {
    serde_json::from_slice(value).map_err(|e| StoreError::Damaged(e.to_string()))
}

pub(super) fn text(value: &[u8]) -> Result<String> {
    let text = std::str::from_utf8(value).map_err(|e| StoreError::Damaged(e.to_string()));
    text.map(str::to_string)
}
