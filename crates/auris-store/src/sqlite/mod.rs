//! The SQLite adapter: one file, one connection that writes and two that read.
//! In WAL mode a reader never waits for the writer.

use std::collections::HashSet;
use std::fs::{File, TryLockError};
use std::io::ErrorKind;
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::thread::ThreadId;
use std::time::Duration;

use rusqlite::{Connection, ErrorCode, OpenFlags};

use crate::{Change, Result, Store, StoreError, View};

mod access;
mod index;
mod table;
mod user;

use access::Access;

const FILE: &str = "library.sqlite";
const LOCK: &str = "library.lock";
/// `user_version` of the file. A change of the tables adds one, and a step to
/// `create` for the files of the version before.
const VERSION: u32 = 1;
/// What the tests change.
#[derive(Clone, Copy)]
pub(crate) struct Settings {
    /// Pages in the WAL before a commit copies them to the file.
    pub(crate) checkpoint_pages: u32,
    /// Size of a full disk, in pages.
    pub(crate) max_pages: u32,
    /// Under this, a scan would read files for nothing: room for the WAL, twice,
    /// and for a few pictures.
    pub(crate) min_free_bytes: u64,
}

pub(crate) const SETTINGS: Settings = Settings {
    // The default of SQLite. A person's change waits for the checkpoint of a
    // scan, but on the SD card of a Raspberry Pi fewer pages did not shorten it.
    checkpoint_pages: 1000,
    // the limit of SQLite
    max_pages: 4_294_967_294,
    min_free_bytes: 20_000_000,
};

/// Opens, or creates, the library in `dir`.
pub fn open_sqlite(dir: &Path) -> Result<Box<dyn Store>> {
    Ok(Box::new(SqliteStore::open(dir, SETTINGS)?))
}

pub(crate) struct SqliteStore {
    writer: Mutex<Connection>,
    /// For a few records, then for whole lists. `None`: the writer reads too.
    readers: Option<[Mutex<Connection>; 2]>,
    /// Threads that have a view or a change.
    holders: Mutex<HashSet<ThreadId>>,
    dir: PathBuf,
    min_free_bytes: u64,
    /// Last: released once the connections are closed.
    _lock: Lock,
}

struct Lock(File);

impl Drop for Lock {
    fn drop(&mut self) {
        // closing is not enough: on Linux a program being started has a copy of
        // the file for a moment, and the copy keeps the lock
        let _ = self.0.unlock();
    }
}

impl SqliteStore {
    pub(crate) fn open(dir: &Path, settings: Settings) -> Result<Self> {
        std::fs::create_dir_all(dir).map_err(|e| file_error(dir, &e))?;
        let lock = lock(&dir.join(LOCK))?;
        let path = dir.join(FILE);
        let (writer, readers) = match open_three(&path, settings) {
            Ok((writer, readers)) => (writer, Some(readers)),
            Err(e @ (StoreError::Damaged(_) | StoreError::NewerVersion(_))) => return Err(e),
            // the memory they share is a file: a full disk, or a network folder,
            // can refuse it
            Err(e) => {
                let writer = open_writer(&path, settings, true)?;
                tracing::warn!("library: a single connection, reads wait for writes: {e}");
                (writer, None)
            }
        };
        Ok(SqliteStore {
            writer: Mutex::new(writer),
            readers: readers.map(|r| r.map(Mutex::new)),
            holders: Mutex::default(),
            dir: dir.to_path_buf(),
            min_free_bytes: settings.min_free_bytes,
            _lock: lock,
        })
    }

    fn reader(&self, i: usize) -> &Mutex<Connection> {
        self.readers.as_ref().map_or(&self.writer, |r| &r[i])
    }
}

impl Store for SqliteStore {
    fn view(&self) -> Result<Box<dyn View + '_>> {
        Ok(Box::new(Access::begin(self, self.reader(0), "BEGIN")?))
    }

    fn long_view(&self) -> Result<Box<dyn View + '_>> {
        Ok(Box::new(Access::begin(self, self.reader(1), "BEGIN")?))
    }

    fn change(&self) -> Result<Box<dyn Change + '_>> {
        Ok(Box::new(Access::begin(
            self,
            &self.writer,
            "BEGIN IMMEDIATE",
        )?))
    }

    fn check_room(&self, bytes: u64) -> Result<()> {
        let needed = bytes.max(self.min_free_bytes);
        // unknown: the changes will tell
        let free = fs2::available_space(&self.dir).unwrap_or(u64::MAX);
        if free >= needed {
            return Ok(());
        }
        Err(StoreError::DiskFull(format!(
            "Disk almost full: {} MB free, {} MB needed to change the library. \
             Free some space and try again.",
            free / 1_000_000,
            needed / 1_000_000
        )))
    }
}

/// SQLite lets two programs open the same file: two Auris would each keep lists
/// the other one changes.
fn lock(path: &Path) -> Result<Lock> {
    let file = File::options()
        .create(true)
        .truncate(false)
        .write(true)
        .open(path)
        .map_err(|e| file_error(path, &e))?;
    match file.try_lock() {
        Ok(()) => {}
        Err(TryLockError::WouldBlock) => {
            let message = format!("another Auris has {}", path.display());
            return Err(StoreError::Busy(message));
        }
        // some network folders have no locks
        Err(TryLockError::Error(e)) => {
            tracing::warn!("library: {} not locked: {e}", path.display())
        }
    }
    Ok(Lock(file))
}

fn file_error(path: &Path, e: &std::io::Error) -> StoreError {
    let message = format!("{}: {e}", path.display());
    match e.kind() {
        ErrorKind::StorageFull => StoreError::DiskFull(message),
        ErrorKind::PermissionDenied | ErrorKind::ReadOnlyFilesystem => {
            StoreError::ReadOnly(message)
        }
        _ => StoreError::Io(message),
    }
}

fn open_three(path: &Path, settings: Settings) -> Result<(Connection, [Connection; 2])> {
    let writer = open_writer(path, settings, false)?;
    let reader = || {
        let c = connect(path, settings, false)?;
        c.pragma_update(None, "query_only", true).map_err(error)?;
        Result::Ok(c)
    };
    Ok((writer, [reader()?, reader()?]))
}

fn open_writer(path: &Path, settings: Settings, alone: bool) -> Result<Connection> {
    let c = connect(path, settings, alone)?;
    if version(&c)? == 0 {
        create(&c)?;
    }
    // Shared memory that can only be read opens, then refuses every write.
    c.execute_batch("BEGIN IMMEDIATE; ROLLBACK")
        .map_err(error)?;
    // Not `quick_check`: it does not compare the indexes with their tables, and a
    // changed bit in an index hides a record.
    let state: String = c
        .query_row("PRAGMA integrity_check(1)", [], |row| row.get(0))
        .map_err(error)?;
    match state.as_str() {
        "ok" => Ok(c),
        _ => Err(StoreError::Damaged(state)),
    }
}

fn version(c: &Connection) -> Result<u32> {
    let version = c.pragma_query_value(None, "user_version", |row| row.get::<_, i32>(0));
    Ok(version.map_err(error)?.cast_unsigned())
}

/// All or nothing, the version included.
fn create(c: &Connection) -> Result<()> {
    let tables: String = table::INDEX
        .iter()
        .chain(&table::USER)
        .map(table::Table::create)
        .collect();
    let all = format!("BEGIN IMMEDIATE; {tables} PRAGMA user_version={VERSION}; COMMIT;");
    c.execute_batch(&all).map_err(error)
}

fn connect(path: &Path, settings: Settings, alone: bool) -> Result<Connection> {
    let flags = OpenFlags::SQLITE_OPEN_READ_WRITE
        | OpenFlags::SQLITE_OPEN_CREATE
        | OpenFlags::SQLITE_OPEN_NO_MUTEX;
    let c = Connection::open_with_flags(path, flags).map_err(error)?;
    c.busy_timeout(Duration::from_secs(10)).map_err(error)?;
    c.set_prepared_statement_cache_capacity(128);
    if alone {
        // before anything is read, else the shared memory is opened
        c.execute_batch("PRAGMA locking_mode=EXCLUSIVE")
            .map_err(error)?;
    }
    // before the settings: they write
    match version(&c)? {
        0..=VERSION => {}
        newer => return Err(StoreError::NewerVersion(newer)),
    }
    let mode: String = c
        .query_row("PRAGMA journal_mode=WAL", [], |row| row.get(0))
        .map_err(error)?;
    if mode != "wal" {
        return Err(StoreError::Io(format!("journal mode {mode}, not wal")));
    }
    // FULL: a commit that answers is on the disk. fullfsync: on macOS too.
    // mmap: with it, a disk error would stop the program.
    // journal_size_limit: one large change must not leave a large file.
    c.execute_batch(&format!(
        "PRAGMA synchronous=FULL; PRAGMA fullfsync=ON; PRAGMA cache_size=-8000; \
         PRAGMA mmap_size=0; PRAGMA journal_size_limit=8000000; \
         PRAGMA wal_autocheckpoint={}; PRAGMA max_page_count={};",
        settings.checkpoint_pages, settings.max_pages
    ))
    .map_err(error)?;
    Ok(c)
}

fn error(e: rusqlite::Error) -> StoreError {
    let text = e.to_string();
    let code = match &e {
        rusqlite::Error::SqlInputError { error, .. } => Some(error.code),
        e => e.sqlite_error_code(),
    };
    match code {
        Some(ErrorCode::DiskFull) => StoreError::DiskFull(
            "Disk full: the library was not changed. Free some space and try again.".into(),
        ),
        Some(ErrorCode::DatabaseBusy | ErrorCode::DatabaseLocked) => StoreError::Busy(text),
        Some(ErrorCode::ReadOnly | ErrorCode::PermissionDenied) => StoreError::ReadOnly(text),
        // `Unknown` is an error in the SQL: ours is always the same, so a table
        // or a column is missing
        Some(ErrorCode::DatabaseCorrupt | ErrorCode::NotADatabase | ErrorCode::Unknown) => {
            StoreError::Damaged(text)
        }
        _ => StoreError::Io(text),
    }
}

#[cfg(test)]
mod tests;
