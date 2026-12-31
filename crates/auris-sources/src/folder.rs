//! Calls on a music folder, each on a thread of its own: a share that stopped
//! answering (NAS switched off after the mount, #1011) holds that thread and
//! nothing else. Nothing can interrupt such a call: it ends when the share
//! answers again, and the folder is then used again.

use std::collections::BTreeMap;
use std::fs::File;
use std::io::{self, Read, Seek, SeekFrom};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, Weak};
use std::time::{Duration, Instant};

use auris_core::{AurisError, MutexExt, Result, contain};
use tokio::sync::{Notify, Semaphore, oneshot};

use crate::manager::block_on;

/// Silence after which a folder counts as hung: the disks of a sleeping NAS
/// need about 10 s to start.
const LIMIT: Duration = Duration::from_secs(15);

/// Calls at once on one folder, so the most threads a hung one can hold.
const CALLS: usize = 8;

/// How often to look whether the folder hangs.
const LOOK: Duration = Duration::from_millis(500);

pub(crate) struct Folder {
    path: PathBuf,
    limit: Duration,
    turns: Arc<Semaphore>,
    running: Mutex<Vec<Weak<Call>>>,
    /// Whether the thread of `watch` runs.
    watched: AtomicBool,
    /// Told again and again while the folder hangs.
    hung: Notify,
}

/// A running call: when the folder last answered it.
pub(crate) struct Call(Mutex<Instant>);

impl Call {
    /// To be called at each answer of the folder: a long listing is no hang.
    pub(crate) fn step(&self) {
        *self.0.lock_or_recover() = Instant::now();
    }

    fn silence(&self) -> Duration {
        self.0.lock_or_recover().elapsed()
    }
}

impl Folder {
    /// The one of this path, shared by all that use it.
    pub(crate) fn of(path: &Path) -> Arc<Self> {
        Self::with_limit(path, LIMIT)
    }

    /// `limit` only counts for the first user of the path.
    pub(crate) fn with_limit(path: &Path, limit: Duration) -> Arc<Self> {
        static ALL: Mutex<BTreeMap<PathBuf, Weak<Folder>>> = Mutex::new(BTreeMap::new());
        let mut all = ALL.lock_or_recover();
        all.retain(|_, folder| folder.strong_count() > 0);
        if let Some(folder) = all.get(path).and_then(Weak::upgrade) {
            return folder;
        }
        let folder = Arc::new(Folder {
            path: path.to_path_buf(),
            limit,
            turns: Arc::new(Semaphore::new(CALLS)),
            running: Mutex::default(),
            watched: AtomicBool::new(false),
            hung: Notify::new(),
        });
        all.insert(path.to_path_buf(), Arc::downgrade(&folder));
        folder
    }

    /// Runs `work` and waits for it as long as the folder answers. Refused at
    /// once while an earlier call hangs. A panic in `work` is an error.
    ///
    /// No tokio timer here: polled while the server stops, it would panic, and
    /// requests do wait for a hung folder at that moment.
    pub(crate) async fn call<T: Send + 'static>(
        self: &Arc<Self>,
        work: impl FnOnce(&Call) -> T + Send + 'static,
    ) -> Result<T> {
        self.require_answers()?;
        let turn = tokio::select! {
            turn = self.turns.clone().acquire_owned() => turn,
            () = self.hung.notified() => return Err(self.no_answer()),
        };
        let turn = turn.map_err(|e| AurisError::other(e.to_string()))?;
        let (tx, rx) = oneshot::channel();
        let call = self.enter();
        self.watch()?;
        // the thread keeps the folder known as hung, even without its source
        let folder = self.clone();
        spawn("auris-folder", move || {
            #[cfg(test)]
            crate::test_hang::touch(&folder.path);
            // not carried from the caller's thread: a panic would stop Auris (#1129)
            let out = contain(|| work(&call));
            // before the answer: the next call finds a free turn
            drop((call, turn, folder));
            drop(tx.send(out));
        })?;
        tokio::select! {
            biased;
            out = rx => out.unwrap_or(Err(AurisError::Internal)),
            () = self.hung.notified() => Err(self.no_answer()),
        }
    }

    /// The same for code that is not async: never on an async worker, which
    /// would wait for the folder too.
    pub(crate) fn call_blocking<T: Send + 'static>(
        self: &Arc<Self>,
        work: impl FnOnce(&Call) -> T + Send + 'static,
    ) -> Result<T> {
        block_on(self.call(work))
    }

    /// Tells the callers that wait when the folder hangs. One thread for all of
    /// them, which ends with the last call.
    fn watch(self: &Arc<Self>) -> Result<()> {
        if self.watched.swap(true, Ordering::SeqCst) {
            return Ok(());
        }
        let folder = self.clone();
        let look = move || {
            let mut told = false;
            loop {
                std::thread::sleep(LOOK.min(folder.limit / 4));
                if let Err(e) = folder.require_answers() {
                    if !told {
                        tracing::warn!("{e}");
                    }
                    told = true;
                    folder.hung.notify_waiters();
                }
                let running = folder.running.lock_or_recover();
                if running.iter().all(|call| call.strong_count() == 0) {
                    // under the lock: a new call enters first, then looks
                    folder.watched.store(false, Ordering::SeqCst);
                    return;
                }
            }
        };
        spawn("auris-folders", look).inspect_err(|_| self.watched.store(false, Ordering::SeqCst))
    }

    /// Notes a call that lasts as long as what this returns.
    fn enter(&self) -> Arc<Call> {
        let call = Arc::new(Call(Mutex::new(Instant::now())));
        let mut running = self.running.lock_or_recover();
        running.retain(|call| call.strong_count() > 0);
        running.push(Arc::downgrade(&call));
        call
    }

    fn require_answers(&self) -> Result<()> {
        let mut running = self.running.lock_or_recover();
        running.retain(|call| call.strong_count() > 0);
        let mut calls = running.iter().filter_map(Weak::upgrade);
        if calls.any(|call| call.silence() >= self.limit) {
            return Err(self.no_answer());
        }
        Ok(())
    }

    fn no_answer(&self) -> AurisError {
        AurisError::other(format!(
            "Folder not answering: {}. Is the NAS switched off or the network down? \
             The folder is used again as soon as it answers.",
            self.path.display()
        ))
    }
}

fn spawn(name: &str, work: impl FnOnce() + Send + 'static) -> Result<()> {
    let thread = std::thread::Builder::new().name(name.into());
    thread.spawn(work).map(drop).map_err(AurisError::Io)
}

/// An open file of the folder. It is read on the thread of its reader, which a
/// hung share holds; the folder then counts as hung for all the others.
pub(crate) struct FolderFile {
    pub(crate) file: File,
    pub(crate) folder: Arc<Folder>,
}

impl Read for FolderFile {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        let _call = self.folder.enter();
        #[cfg(test)]
        crate::test_hang::touch(&self.folder.path);
        self.file.read(buf)
    }
}

impl Seek for FolderFile {
    fn seek(&mut self, to: SeekFrom) -> io::Result<u64> {
        let _call = self.folder.enter();
        self.file.seek(to)
    }
}

/// An error if the folder `path` does not answer now: to be asked before code
/// that uses it on an async worker.
pub async fn folder_answers(path: &Path) -> Result<()> {
    let dir = path.to_path_buf();
    // a missing folder does answer
    let look = move |_: &Call| drop(dir.metadata());
    Folder::of(path).call(look).await
}

/// Runs `work`, which uses the folder `path`, and gives up if the folder does
/// not answer. Blocks: never on an async worker.
pub fn on_folder<T: Send + 'static>(
    path: &Path,
    work: impl FnOnce() -> T + Send + 'static,
) -> Result<T> {
    Folder::of(path).call_blocking(move |_| work())
}

/// Whether a folder entry is a folder. Asks the disk only for a link: the entry
/// itself may be the mount point of a share that hangs.
pub fn entry_is_dir(entry: &std::fs::DirEntry) -> bool {
    match entry.file_type() {
        Ok(kind) if !kind.is_symlink() => kind.is_dir(),
        _ => entry.path().is_dir(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::test_hang::freeze;

    const SHORT: Duration = Duration::from_millis(300);

    fn folder() -> Arc<Folder> {
        let path = std::env::temp_dir().join(format!("auris-1011-{}", uuid::Uuid::new_v4()));
        Folder::with_limit(&path, SHORT)
    }

    fn running(folder: &Folder) -> usize {
        let running = folder.running.lock_or_recover();
        running.iter().filter(|c| c.strong_count() > 0).count()
    }

    #[tokio::test]
    async fn a_hung_folder_holds_few_threads_and_comes_back_1011() {
        let folder = folder();
        let frozen = freeze(&folder.path);
        let mut refreshes = tokio::task::JoinSet::new();
        for _ in 0..40 {
            let folder = folder.clone();
            refreshes.spawn(async move { folder.call(|_| ()).await });
        }
        while let Some(answer) = refreshes.join_next().await {
            let why = answer.unwrap().unwrap_err().to_string();
            assert!(why.contains("Folder not answering"), "{why}");
        }
        assert_eq!(running(&folder), CALLS);

        // known as hung: no wait and no thread for the next ones
        let asked = Instant::now();
        assert!(folder.call(|_| ()).await.is_err());
        assert!(folder.call_blocking(|_| ()).is_err());
        assert!(asked.elapsed() < SHORT);
        assert_eq!(running(&folder), CALLS);

        drop(frozen);
        while running(&folder) > 0 {
            tokio::time::sleep(Duration::from_millis(5)).await;
        }
        assert_eq!(folder.call(|_| 7).await.unwrap(), 7);
        assert_eq!(folder.call_blocking(|_| 8).unwrap(), 8);
    }

    #[tokio::test]
    async fn a_caller_that_left_does_not_hide_the_hang_1011() {
        let folder = folder();
        let _frozen = freeze(&folder.path);
        let left = tokio::time::timeout(SHORT / 10, folder.call(|_| ()));
        assert!(left.await.is_err());
        tokio::time::sleep(SHORT).await;
        assert!(folder.call(|_| ()).await.is_err());
        assert_eq!(running(&folder), 1);
    }

    #[tokio::test]
    async fn a_long_call_is_no_hang_while_the_folder_answers_1011() {
        let folder = folder();
        let listing = folder.call(|call| {
            for _ in 0..12 {
                std::thread::sleep(SHORT / 6);
                call.step();
            }
            "listed"
        });
        assert_eq!(listing.await.unwrap(), "listed");
    }

    #[tokio::test]
    async fn a_read_that_hangs_marks_the_folder_1011() {
        let folder = folder();
        std::fs::write(&folder.path, b"music").unwrap();
        let file = File::open(&folder.path).unwrap();
        let mut file = FolderFile {
            file,
            folder: folder.clone(),
        };
        let frozen = freeze(&folder.path);
        let reader = std::thread::spawn(move || {
            let mut read = String::new();
            file.read_to_string(&mut read).map(|_| read)
        });
        tokio::time::sleep(SHORT * 2).await;
        assert!(folder_answers(&folder.path).await.is_err());
        assert_eq!(running(&folder), 1, "no thread was tried");

        drop(frozen);
        assert_eq!(reader.join().unwrap().unwrap(), "music");
        folder_answers(&folder.path).await.unwrap();
        std::fs::remove_file(&folder.path).unwrap();
    }

    /// A tokio timer panics when it is polled on a runtime that stops, and a
    /// panic ends a release build: exit code 134 instead of a clean stop.
    #[test]
    fn a_request_that_waits_survives_the_stop_1011() {
        let folder = folder();
        let _frozen = freeze(&folder.path);
        let runtime = tokio::runtime::Runtime::new().unwrap();
        let (handle, waits) = (runtime.handle().clone(), folder.clone());
        let request = std::thread::spawn(move || handle.block_on(waits.call(|_| ())));
        while running(&folder) == 0 {
            std::thread::yield_now();
        }
        runtime.shutdown_timeout(Duration::ZERO);
        assert!(request.join().expect("no panic").is_err());
    }

    /// With the hook of the server, in a process of its own: a folder thread
    /// that is not contained would stop it (#1129).
    #[test]
    fn a_panic_on_a_folder_is_an_error_1011() {
        const CHILD: &str = "AURIS_TEST_FOLDER_PANIC";
        if std::env::var_os(CHILD).is_some() {
            auris_core::abort_on_panic();
            let folder = folder();
            let broken = folder.call_blocking(|_| panic!("simulated bug in a folder"));
            assert!(matches!(broken, Err(AurisError::Internal)), "{broken:?}");
            assert_eq!(running(&folder), 0);
            assert_eq!(folder.call_blocking(|_| 7).unwrap(), 7);
            return;
        }
        let name = "folder::tests::a_panic_on_a_folder_is_an_error_1011";
        let child = std::process::Command::new(std::env::current_exe().unwrap())
            .args(["--exact", name, "--nocapture"])
            .env(CHILD, "1")
            .output()
            .unwrap();
        assert!(child.status.success(), "{child:?}");
        assert!(String::from_utf8_lossy(&child.stderr).contains("simulated bug in a folder"));
    }

    #[test]
    fn the_hang_of_a_path_is_known_to_all_its_users_1011() {
        let folder = folder();
        let frozen = freeze(&folder.path);
        assert!(folder.call_blocking(|_| ()).is_err());
        let path = folder.path.clone();
        drop(folder);
        assert!(on_folder(&path, || ()).is_err());
        drop(frozen);
    }
}
