//! The tables, and the checksum that ends each of their rows: SQLite alone does
//! not see a changed bit in a value.

use rusqlite::types::ValueRef;
use serde::de::DeserializeOwned;

use super::error;
use crate::{Result, StoreError};

/// The records are JSON: a new tag needs no new column. A column of its own is
/// only for what is searched or sorted.
pub(super) struct Table {
    pub(super) name: &'static str,
    /// Name, then type. The first one is the key.
    columns: &'static [&'static str],
    /// Several columns together.
    unique: &'static str,
}

const fn table(name: &'static str, columns: &'static [&'static str]) -> Table {
    Table {
        name,
        columns,
        unique: "",
    }
}

const ID: &str = "id TEXT PRIMARY KEY";
const TRACK_ID: &str = "track_id TEXT PRIMARY KEY";
const KEY: &str = "key TEXT PRIMARY KEY";
const SEQ: &str = "seq INTEGER PRIMARY KEY";
const DATA: &str = "data BLOB NOT NULL";

pub(super) const TRACKS: Table = table("tracks", &[ID, "uri TEXT NOT NULL UNIQUE", DATA]);
pub(super) const ALBUMS: Table = table("albums", &[ID, "key TEXT NOT NULL UNIQUE", DATA]);
pub(super) const ARTISTS: Table = table("artists", &[ID, "key TEXT NOT NULL UNIQUE", DATA]);
pub(super) const COVERS: Table = table("covers", &[TRACK_ID, "digest BLOB NOT NULL"]);
pub(super) const BIOS: Table = table("bios", &[KEY, "text TEXT NOT NULL"]);
pub(super) const LOUDNESS: Table = table("loudness", &[TRACK_ID, "lufs REAL NOT NULL"]);
/// The empty id says that the list is made.
pub(super) const UNREAD_DEPTHS: Table = table("unread_depths", &[TRACK_ID]);
pub(super) const RESTORED: Table = table("restored", &[ID]);
pub(super) const UNREAD_SOURCES: Table = table("unread_sources", &[ID]);

pub(super) const FAVORITES: Table = Table {
    unique: ", UNIQUE(kind, id)",
    ..table(
        "favorites",
        &[SEQ, "kind TEXT NOT NULL", "id TEXT NOT NULL"],
    )
};
pub(super) const PINS: Table = Table {
    name: "pins",
    ..FAVORITES
};
pub(super) const HISTORY: Table = table(
    "history",
    &[SEQ, "at INTEGER NOT NULL", "track_id TEXT NOT NULL"],
);
pub(super) const SKIPS: Table = Table {
    name: "skips",
    ..HISTORY
};
pub(super) const PLAYLISTS: Table = table("playlists", &[ID, DATA]);
pub(super) const SHARES: Table = table("shares", &["token TEXT PRIMARY KEY", DATA]);
pub(super) const RATINGS: Table = table("ratings", &[ID, "rating INTEGER NOT NULL"]);
pub(super) const BOOKMARKS: Table = table("bookmarks", &[TRACK_ID, DATA]);
/// One row: the server has one user.
pub(super) const APP_QUEUE: Table = table("app_queue", &[ID, DATA]);
pub(super) const MATCH_CHOICES: Table = table("match_choices", &[KEY, "uri TEXT NOT NULL"]);

/// About the file itself.
pub(super) const META: Table = table("meta", &[KEY, "value TEXT NOT NULL"]);

pub(super) const INDEX: [Table; 9] = [
    TRACKS,
    ALBUMS,
    ARTISTS,
    COVERS,
    BIOS,
    LOUDNESS,
    UNREAD_DEPTHS,
    RESTORED,
    UNREAD_SOURCES,
];
pub(super) const USER: [Table; 10] = [
    FAVORITES,
    PINS,
    HISTORY,
    SKIPS,
    PLAYLISTS,
    SHARES,
    RATINGS,
    BOOKMARKS,
    APP_QUEUE,
    MATCH_CHOICES,
];

impl Table {
    pub(super) fn column(&self, i: usize) -> &'static str {
        self.columns[i].split(' ').next().unwrap_or_default()
    }

    /// Every column but the first, then the checksum, each written by `f`.
    fn rest(&self, f: impl Fn(&str) -> String) -> String {
        let names = (1..self.columns.len()).map(|i| self.column(i));
        let names: Vec<String> = names.chain(["crc"]).map(f).collect();
        names.join(",")
    }

    // Not `WITHOUT ROWID`: a changed bit in the key of a row then shows at the
    // opening, where the index no longer agrees with the table.
    pub(super) fn create(&self) -> String {
        format!(
            "CREATE TABLE {}({}, crc INTEGER NOT NULL{}) STRICT;",
            self.name,
            self.columns.join(", "),
            self.unique
        )
    }

    pub(super) fn select(&self, end: &str) -> String {
        let rest = self.rest(str::to_string);
        format!("SELECT {},{rest} FROM {} {end}", self.column(0), self.name)
    }

    /// Writes nothing if the row is already the same: a rescan of an unchanged
    /// library costs no write.
    pub(super) fn put(&self) -> String {
        let values = vec!["?"; self.columns.len() + 1].join(",");
        format!(
            "INSERT INTO {} VALUES({values}) ON CONFLICT({}) DO UPDATE SET {} WHERE ({}) IS NOT ({})",
            self.name,
            self.column(0),
            self.rest(|c| format!("{c}=excluded.{c}")),
            self.rest(str::to_string),
            self.rest(|c| format!("excluded.{c}")),
        )
    }
}

/// Of the table, the key and the columns: a value of another row is wrong too.
pub(super) fn checksum<'a>(table: &Table, values: impl Iterator<Item = ValueRef<'a>>) -> i64 {
    let mut sum = crc32fast::Hasher::new();
    sum.update(table.name.as_bytes());
    for value in values {
        match value {
            ValueRef::Null => sum.update(&[0]),
            ValueRef::Integer(i) => sum.update(&i.to_le_bytes()),
            ValueRef::Real(r) => sum.update(&r.to_le_bytes()),
            // the length: `ab`, `c` is not `a`, `bc`
            ValueRef::Text(b) | ValueRef::Blob(b) => {
                sum.update(&(b.len() as u64).to_le_bytes());
                sum.update(b);
            }
        }
    }
    sum.finalize().into()
}

/// A row whose checksum is right.
pub(super) struct Row<'a> {
    table: &'a Table,
    row: &'a rusqlite::Row<'a>,
}

impl<'a> Row<'a> {
    /// Of `Table::select`. `None` if the row is damaged.
    pub(super) fn checked(table: &'a Table, row: &'a rusqlite::Row<'a>) -> Result<Option<Self>> {
        let count = table.columns.len();
        let values: Vec<ValueRef> = (0..=count)
            .map(|i| row.get_ref(i).map_err(error))
            .collect::<Result<_>>()?;
        let sum = checksum(table, values[..count].iter().copied());
        Ok((values[count] == ValueRef::Integer(sum)).then_some(Row { table, row }))
    }

    pub(super) fn get<T: rusqlite::types::FromSql>(&self, i: usize) -> Result<T> {
        self.row.get(i).map_err(|e| self.damaged(e))
    }

    pub(super) fn text(&self, i: usize) -> Result<&str> {
        let value = self.row.get_ref(i).map_err(error)?;
        value.as_str().map_err(|e| self.damaged(e))
    }

    pub(super) fn json<T: DeserializeOwned>(&self, i: usize) -> Result<T> {
        let value = self.row.get_ref(i).map_err(error)?;
        let bytes = value.as_blob().map_err(|e| self.damaged(e))?;
        serde_json::from_slice(bytes).map_err(|e| self.damaged(e))
    }

    fn damaged(&self, e: impl std::fmt::Display) -> StoreError {
        StoreError::Damaged(format!("{}: {e}", self.table.name))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_checksum_covers_the_table_the_key_and_the_edges_of_the_values() {
        let of = |table: &Table, values: &[&str]| {
            checksum(table, values.iter().map(|v| ValueRef::from(*v)))
        };
        let sum = of(&TRACKS, &["ab", "c"]);
        assert_eq!(sum, of(&TRACKS, &["ab", "c"]));
        assert_ne!(sum, of(&TRACKS, &["a", "bc"]));
        assert_ne!(sum, of(&TRACKS, &["xb", "c"]));
        assert_ne!(sum, of(&ALBUMS, &["ab", "c"]));
        let number = |i| checksum(&RATINGS, [ValueRef::Integer(i)].into_iter());
        assert_ne!(number(1), number(2));
        let real = |r| checksum(&LOUDNESS, [ValueRef::Real(r)].into_iter());
        assert_ne!(real(-9.5), real(-9.0));
    }
}
