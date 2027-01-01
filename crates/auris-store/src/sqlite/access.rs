//! A view or a change: one transaction on one connection.

use std::cell::Cell;
use std::sync::{Mutex, MutexGuard};

use auris_core::MutexExt;
use rusqlite::types::ValueRef;
use rusqlite::{Connection, params_from_iter};
use serde::Serialize;

use super::table::{Row, Table, checksum};
use super::{SqliteStore, error};
use crate::{Change, Result, StoreError, View};

pub(super) struct Access<'a> {
    connection: MutexGuard<'a, Connection>,
    /// A write was refused: SQLite may have undone the change, and the next
    /// writes would each be a change of their own.
    failed: Cell<bool>,
    damaged: Cell<usize>,
    _holder: Holder<'a>,
}

/// The mark of this thread in `SqliteStore::holders`.
struct Holder<'a>(&'a SqliteStore);

impl Drop for Holder<'_> {
    fn drop(&mut self) {
        let mut holders = self.0.holders.lock_or_recover();
        holders.remove(&std::thread::current().id());
    }
}

impl Drop for Access<'_> {
    fn drop(&mut self) {
        // after `commit`, there is nothing to undo
        if !self.connection.is_autocommit() {
            let _ = self.connection.execute_batch("ROLLBACK");
        }
    }
}

impl<'a> Access<'a> {
    pub(super) fn begin(
        store: &'a SqliteStore,
        connection: &'a Mutex<Connection>,
        begin: &str,
    ) -> Result<Self> {
        let thread = std::thread::current().id();
        if !store.holders.lock_or_recover().insert(thread) {
            let message = "this thread already has a view or a change";
            return Err(StoreError::Busy(message.into()));
        }
        let holder = Holder(store);
        let connection = connection.lock_or_recover();
        connection.execute_batch(begin).map_err(error)?;
        Ok(Access {
            connection,
            failed: Cell::new(false),
            damaged: Cell::new(0),
            _holder: holder,
        })
    }

    /// The row whose columns have these values.
    pub(super) fn find<T>(
        &self,
        table: &Table,
        by: &[(usize, &str)],
        read: impl FnOnce(&Row) -> Result<T>,
    ) -> Result<Option<T>> {
        let tests: Vec<String> = by
            .iter()
            .map(|(i, _)| format!("{}=?", table.column(*i)))
            .collect();
        let sql = table.select(&format!("WHERE {}", tests.join(" AND ")));
        let mut query = self.connection.prepare_cached(&sql).map_err(error)?;
        let mut rows = query
            .query(params_from_iter(by.iter().map(|(_, value)| value)))
            .map_err(error)?;
        let Some(row) = rows.next().map_err(error)? else {
            return Ok(None);
        };
        // the values too: a damaged index can lead to another row
        match Row::checked(table, row)? {
            Some(row) if by.iter().all(|(i, v)| row.text(*i).is_ok_and(|t| t == *v)) => {
                read(&row).map(Some)
            }
            _ => Err(StoreError::Damaged(format!("{} {by:?}", table.name))),
        }
    }

    /// The id of the row whose second column is `key`, without the checksum, which
    /// is wrong when the record is damaged. The opening has compared both columns
    /// with their indexes.
    pub(super) fn id_of(&self, table: &Table, key: &str) -> Result<Option<String>> {
        let sql = format!("SELECT id FROM {} WHERE {}=?", table.name, table.column(1));
        let mut query = self.connection.prepare_cached(&sql).map_err(error)?;
        let mut rows = query.query([key]).map_err(error)?;
        let Some(row) = rows.next().map_err(error)? else {
            return Ok(None);
        };
        let id = row.get(0).map(Some);
        id.map_err(|e| StoreError::Damaged(format!("{}: {e}", table.name)))
    }

    /// The first two columns of each row, without the checksum: see `id_of`.
    pub(super) fn ids_and_keys(&self, table: &Table) -> Result<Vec<(String, String)>> {
        let sql = format!("SELECT id,{} FROM {}", table.column(1), table.name);
        let mut query = self.connection.prepare_cached(&sql).map_err(error)?;
        let rows = query.query_map([], |row| Ok((row.get(0)?, row.get(1)?)));
        rows.and_then(Iterator::collect).map_err(error)
    }

    /// Every row, in the order of the columns `order` if there are any. Those
    /// that are damaged are left out and counted.
    pub(super) fn each(
        &self,
        table: &Table,
        order: &str,
        f: &mut dyn FnMut(&Row) -> Result<()>,
    ) -> Result<()> {
        let end = match order {
            "" => String::new(),
            order => format!("ORDER BY {order}"),
        };
        let sql = table.select(&end);
        let mut query = self.connection.prepare_cached(&sql).map_err(error)?;
        let mut rows = query.query([]).map_err(error)?;
        let mut damaged = 0;
        while let Some(row) = rows.next().map_err(error)? {
            match Row::checked(table, row)?.map(|row| f(&row)) {
                Some(Ok(())) => {}
                None | Some(Err(StoreError::Damaged(_))) => damaged += 1,
                Some(Err(e)) => return Err(e),
            }
        }
        if damaged > 0 {
            tracing::warn!("library: {damaged} damaged records in {}", table.name);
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

    /// One number, from SQL without a checksum.
    pub(super) fn number(&self, sql: &str, values: &[&str]) -> Result<i64> {
        let mut query = self.connection.prepare_cached(sql).map_err(error)?;
        query
            .query_row(params_from_iter(values), |row| row.get(0))
            .map_err(error)
    }

    pub(super) fn count(&self, table: &Table) -> Result<usize> {
        let count = self.number(&format!("SELECT count(*) FROM {}", table.name), &[])?;
        Ok(usize::try_from(count).unwrap_or(0))
    }

    /// Adds a row, or replaces the one with the same key.
    pub(super) fn put(&self, table: &Table, values: &[ValueRef]) -> Result<()> {
        let sum = ValueRef::Integer(checksum(table, values.iter().copied()));
        self.write(&table.put(), values.iter().copied().chain([sum]))?;
        Ok(())
    }

    /// `put` for a record whose second column is unique too.
    pub(super) fn put_record(
        &self,
        table: &Table,
        id: &str,
        key: &str,
        record: &impl Serialize,
    ) -> Result<()> {
        let (name, column) = (table.name, table.column(1));
        self.write(
            &format!("DELETE FROM {name} WHERE {column}=? AND id<>?"),
            [ValueRef::from(key), ValueRef::from(id)],
        )?;
        let json = self.json(record)?;
        self.put(table, &[id.into(), key.into(), json[..].into()])
    }

    /// Removes the rows whose columns have these values, and says how many.
    pub(super) fn remove(&self, table: &Table, by: &[(usize, &str)]) -> Result<usize> {
        let tests: Vec<String> = by
            .iter()
            .map(|(i, _)| format!("{}=?", table.column(*i)))
            .collect();
        let sql = format!("DELETE FROM {} WHERE {}", table.name, tests.join(" AND "));
        self.write(&sql, by.iter().map(|(_, value)| ValueRef::from(*value)))
    }

    pub(super) fn json(&self, record: &impl Serialize) -> Result<Vec<u8>> {
        let json = serde_json::to_vec(record).map_err(|e| StoreError::Io(e.to_string()));
        self.refused(json)
    }

    pub(super) fn write<'v>(
        &self,
        sql: &str,
        values: impl IntoIterator<Item = ValueRef<'v>>,
    ) -> Result<usize> {
        self.check()?;
        let done = self
            .connection
            .prepare_cached(sql)
            .and_then(|mut query| query.execute(params_from_iter(values)));
        self.refused(done.map_err(error))
    }

    fn refused<T>(&self, done: Result<T>) -> Result<T> {
        if done.is_err() {
            self.failed.set(true);
        }
        done
    }

    fn check(&self) -> Result<()> {
        // a disk error undoes the change too, even in a read
        if self.failed.get() || self.connection.is_autocommit() {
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
    fn commit(self: Box<Self>) -> Result<()> {
        self.check()?;
        self.connection.execute_batch("COMMIT").map_err(error)
    }
}

#[cfg(test)]
mod tests {
    use crate::contract::Folder;
    use crate::port::{IndexRead, Store, UserWrite};
    use crate::sqlite::{SETTINGS, SqliteStore};

    use super::*;

    /// SQLite then undoes the whole change by itself, even for a read: what was
    /// written next would stay, alone.
    #[test]
    fn a_failed_read_ends_the_change() {
        let folder = Folder::new();
        let store = SqliteStore::open(&folder.0, SETTINGS).unwrap();
        let mut c = store.change().unwrap();
        c.set_rating("before", 1).unwrap();
        c.commit().unwrap();

        let mut c = Access::begin(&store, &store.writer, "BEGIN IMMEDIATE").unwrap();
        c.set_rating("a", 5).unwrap();
        // the disk stops answering, then answers again
        let log = folder.0.join("library.sqlite-wal");
        let bytes = std::fs::read(&log).unwrap();
        let cut = std::fs::File::options().write(true).open(&log).unwrap();
        cut.set_len(0).unwrap();
        c.connection.execute_batch("PRAGMA shrink_memory").unwrap();
        assert!(matches!(c.bio("a"), Err(StoreError::Io(_))));
        std::fs::write(&log, bytes).unwrap();

        let written = c.set_rating("b", 5);
        let committed = Box::new(c).commit();
        let ratings = store.view().unwrap().ratings().unwrap();
        assert_eq!(ratings, [("before".to_string(), 1)].into());
        assert!(written.is_err() && committed.is_err());
    }
}
