//! The SQLite adapter: one file, one connection that writes and two that read.
//! In WAL mode a reader never waits for the writer.

use std::collections::HashSet;
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::thread::ThreadId;
use std::time::Duration;

use auris_core::MutexExt;
use rusqlite::{Connection, ErrorCode, OpenFlags};

use crate::files::{self, LOCK, Lock, SQLITE as FILE, SQLITE_LOG, WORK_DIR, file_error, lock};
use crate::sled::available_bytes;
use crate::{Change, Result, Store, StoreError, View};

mod access;
mod index;
mod table;
mod user;

use access::Access;
use table::META;

/// `user_version` of the file. A change of the tables adds one, and a step to
/// `create` for the files of the version before.
const VERSION: u32 = 1;
/// Key in `META`.
const CONVERTED_FROM: &str = "converted_from";
/// Time left to another program that has the file, a backup for example.
const WAIT: Duration = Duration::from_secs(10);
/// The same at the opening, which a disk without the locks of SQLite also makes
/// wait, several times.
const OPEN_WAIT: Duration = Duration::from_millis(500);
/// The files of the system, as SQLite uses them, less the locks.
const NO_LOCKS: &str = if cfg!(windows) {
    "win32-none"
} else {
    "unix-none"
};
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
#[cfg(test)]
pub(crate) fn open_sqlite(dir: &Path) -> Result<Box<dyn Store>> {
    let lock = lock_folder(dir)?;
    Ok(Box::new(SqliteStore::open_locked(dir, SETTINGS, lock)?))
}

pub(crate) struct SqliteStore {
    writer: Mutex<Connection>,
    /// For a few records, then for whole lists. `None`: the writer reads too.
    readers: Option<[Mutex<Connection>; 2]>,
    /// Threads that have a view or a change.
    holders: Mutex<HashSet<ThreadId>>,
    dir: PathBuf,
    min_free_bytes: u64,
    /// See `keep_locked`.
    old: Mutex<Vec<Lock>>,
    /// Last: released once the connections are closed.
    _lock: Lock,
}

impl SqliteStore {
    pub(crate) fn open(dir: &Path, settings: Settings) -> Result<Self> {
        Self::open_locked(dir, settings, lock_folder(dir)?)
    }

    /// `lock` is that of `lock_folder`.
    pub(crate) fn open_locked(dir: &Path, settings: Settings, lock: Lock) -> Result<Self> {
        let path = dir.join(FILE);
        let named = |e| match e {
            StoreError::Damaged(e) => StoreError::Damaged(format!("{}: {e}", path.display())),
            StoreError::Busy(e) => StoreError::Busy(format!("{}: {e}", path.display())),
            StoreError::Io(e) => StoreError::Io(format!("{}: {e}", path.display())),
            e => e,
        };
        let (writer, readers) = match open_three(&path, settings) {
            Ok((writer, readers)) => (writer, Some(readers)),
            Err(e @ (StoreError::Damaged(_) | StoreError::NewerVersion(_))) => {
                return Err(named(e));
            }
            Err(e) => {
                let refused = "the disk refuses the file locks of SQLite";
                let (mode, why) = match refuses_locks(dir, settings) {
                    // the memory they share is a file: a full disk, or a network
                    // folder, can refuse it
                    false => (Mode::Alone, e.to_string()),
                    true if lock.held => {
                        let why = format!("{refused}, only {LOCK} keeps another Auris away");
                        (Mode::WithoutLocks, why)
                    }
                    true => return Err(named(StoreError::Io(refused.into()))),
                };
                let writer = open_writer(&path, settings, mode).map_err(named)?;
                tracing::warn!(
                    "library: {}: a single connection, reads wait for writes: {why}",
                    path.display()
                );
                (writer, None)
            }
        };
        for c in readers.iter().flatten().chain([&writer]) {
            c.busy_timeout(WAIT).map_err(error)?;
        }
        Ok(SqliteStore {
            writer: Mutex::new(writer),
            readers: readers.map(|r| r.map(Mutex::new)),
            holders: Mutex::default(),
            dir: dir.to_path_buf(),
            min_free_bytes: settings.min_free_bytes,
            old: Mutex::default(),
            _lock: lock,
        })
    }

    /// Until the end, or a reset: the files of sled, which an Auris that knows
    /// nothing of `LOCK` would open.
    pub(crate) fn keep_locked(&mut self, old: Vec<Lock>) {
        self.old = Mutex::new(old);
    }

    fn reader(&self, i: usize) -> &Mutex<Connection> {
        self.readers.as_ref().map_or(&self.writer, |r| &r[i])
    }

    /// The old library as it was when this one was made from it.
    pub(crate) fn converted_from(&self) -> Result<Option<String>> {
        let v = Access::begin(self, self.reader(0), "BEGIN")?;
        v.find(&META, &[(0, CONVERTED_FROM)], |row| row.get(1))
    }

    pub(crate) fn set_converted_from(&self, mark: &str) -> Result<()> {
        let c = Access::begin(self, &self.writer, "BEGIN IMMEDIATE")?;
        c.put(&META, &[CONVERTED_FROM.into(), mark.into()])?;
        Box::new(c).commit()
    }

    /// Closes it with everything in `FILE` alone: it can be moved.
    pub(crate) fn close(self) -> Result<()> {
        let all = "PRAGMA wal_checkpoint(TRUNCATE)";
        let busy = self
            .writer
            .lock_or_recover()
            .query_row(all, [], |row| row.get::<_, i64>(0))
            .map_err(error)?;
        let log = self.dir.join(SQLITE_LOG[0]);
        drop(self);
        if busy != 0 || std::fs::metadata(&log).is_ok_and(|m| m.len() > 0) {
            return Err(StoreError::Io(format!("{} not emptied", log.display())));
        }
        Ok(())
    }
}

/// Keeps the other Auris away from `dir`, made if it is not there.
pub(crate) fn lock_folder(dir: &Path) -> Result<Lock> {
    std::fs::create_dir_all(dir).map_err(|e| file_error(dir, &e))?;
    lock(&dir.join(LOCK))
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
        // a scan asks for each file; unknown: the changes will tell
        let free = available_bytes(&self.dir).unwrap_or(u64::MAX);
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

    /// The file stays, empty: it is open, and it says that the old library is not
    /// to be converted again. So does `LOCK`: without it a second Auris could
    /// start.
    fn reset(&self) -> Result<()> {
        let c = Access::begin(self, &self.writer, "BEGIN IMMEDIATE")?;
        for table in table::INDEX.iter().chain(&table::USER).chain([&META]) {
            c.write(&format!("DELETE FROM {}", table.name), [])?;
        }
        Box::new(c).commit()?;
        // the deleted rows leave the file too
        let clean = "VACUUM; PRAGMA wal_checkpoint(TRUNCATE)";
        if let Err(e) = self.writer.lock_or_recover().execute_batch(clean) {
            tracing::warn!("library: emptied, but its file is not smaller: {e}");
        }
        // a network folder keeps a file that is open
        self.old.lock_or_recover().clear();
        files::remove_old(&self.dir)
    }
}

/// Whether the disk refuses the locks of SQLite on a new file, which no other
/// program has, and lets it work without them. An SMB share can.
fn refuses_locks(dir: &Path, settings: Settings) -> bool {
    let probe = dir.join(WORK_DIR);
    let opens = |name, mode| open_writer(&probe.join(name), settings, mode).is_ok();
    let refuses = std::fs::create_dir_all(&probe).is_ok()
        && !opens("locks", Mode::Alone)
        && opens("no-locks", Mode::WithoutLocks);
    if let Err(e) = files::retry(|| files::remove(&probe)) {
        tracing::warn!("library: the files of a test are still there: {e}");
    }
    refuses
}

/// Who else can open the file.
#[derive(Clone, Copy, PartialEq)]
enum Mode {
    /// The other connections.
    Shared,
    /// Nobody.
    Alone,
    /// Anybody, and SQLite cannot know: only if `LOCK` is held.
    WithoutLocks,
}

fn open_three(path: &Path, settings: Settings) -> Result<(Connection, [Connection; 2])> {
    let writer = open_writer(path, settings, Mode::Shared)?;
    let reader = || {
        let c = connect(path, settings, Mode::Shared)?;
        c.pragma_update(None, "query_only", true).map_err(error)?;
        Result::Ok(c)
    };
    Ok((writer, [reader()?, reader()?]))
}

fn open_writer(path: &Path, settings: Settings, mode: Mode) -> Result<Connection> {
    let c = connect(path, settings, mode)?;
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
        .chain([&META])
        .map(table::Table::create)
        .collect();
    let all = format!("BEGIN IMMEDIATE; {tables} PRAGMA user_version={VERSION}; COMMIT;");
    c.execute_batch(&all).map_err(error)
}

fn connect(path: &Path, settings: Settings, mode: Mode) -> Result<Connection> {
    let flags = OpenFlags::SQLITE_OPEN_READ_WRITE
        | OpenFlags::SQLITE_OPEN_CREATE
        | OpenFlags::SQLITE_OPEN_NO_MUTEX;
    let c = match mode {
        Mode::WithoutLocks => Connection::open_with_flags_and_vfs(path, flags, NO_LOCKS),
        _ => Connection::open_with_flags(path, flags),
    };
    let c = c.map_err(error)?;
    c.busy_timeout(OPEN_WAIT).map_err(error)?;
    c.set_prepared_statement_cache_capacity(128);
    if mode != Mode::Shared {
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
mod close_tests;
#[cfg(test)]
pub(crate) mod refusing;
#[cfg(test)]
mod tests;
