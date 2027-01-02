//! Source scanning: background threads, progress status and parallel probe loop.

use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};

use auris_core::{AurisError, MutexExt, Result, Source, contain, contain_async};
use auris_sources::SourcesManager;
use futures_util::StreamExt;

use crate::covers::CoverStore;
use crate::probe::{Batch, probe};
use crate::relink::{self, Answers};
use crate::walk::{AudioFile, collect_audio};
use crate::{Library, Memos, groups};

/// Phase of an ongoing scan (#319).
#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize, serde::Deserialize, Default)]
#[serde(rename_all = "lowercase")]
pub enum ScanPhase {
    #[default]
    Idle,
    /// Walking the source tree, discovering audio files.
    Collect,
    /// Probing files (ffprobe) and indexing them.
    Probe,
    /// Scan finished.
    Done,
}

/// Status of an ongoing scan (exposed to the UI).
#[derive(Debug, Clone, serde::Serialize, serde::Deserialize, Default)]
pub struct ScanStatus {
    pub running: bool,
    pub source_id: Option<String>,
    pub source_name: Option<String>,
    pub scanned: usize,
    pub added: usize,
    pub errors: usize,
    pub last_error: Option<String>,
    pub finished_at: Option<i64>,
    /// Audio files discovered so far (grows during the collect phase) (#319).
    pub total: usize,
    /// Current phase of the scan (#319).
    pub phase: ScanPhase,
    /// URI currently being probed (#319).
    pub current: Option<String>,
}

impl Library {
    pub fn scan_status(&self) -> ScanStatus {
        self.scan_status.lock_or_recover().clone()
    }

    /// Launches a background scan for one source. Returns immediately.
    /// Refuses a source without files (streaming, live input): its walk would
    /// go through a whole online catalogue (#463).
    pub fn scan_source(&self, source_id: &str) -> Result<()> {
        if let Some(s) = self.sources.get(source_id)
            && !s.kind.is_scannable()
        {
            return Err(AurisError::other(format!(
                "la source « {} » n'est pas scannable (pas une source de fichiers)",
                s.name
            )));
        }
        self.store.check_room(0)?;
        {
            let mut st = self.scan_status.lock_or_recover();
            if st.running {
                return Err(AurisError::Other("un scan est deja en cours".into()));
            }
            *st = ScanStatus {
                running: true,
                source_id: Some(source_id.to_string()),
                source_name: self.sources.get(source_id).map(|s| s.name),
                phase: ScanPhase::Collect,
                ..Default::default()
            };
        }
        let covers = self.covers.clone();
        let mut answers = Answers::of(&covers);
        let sources = self.sources.clone();
        let status = self.scan_status.clone();
        let sid = source_id.to_string();
        let memo = self.memo.clone();
        *memo.lock_or_recover() = Memos::default();
        let changes = self.changes.clone();
        changes.scan_started();
        std::thread::spawn(move || {
            let rt = match tokio::runtime::Builder::new_current_thread()
                .enable_all()
                .build()
            {
                Ok(r) => r,
                Err(e) => {
                    changes.scan_ended();
                    status.lock_or_recover().last_error = Some(e.to_string());
                    status.lock_or_recover().running = false;
                    status.lock_or_recover().finished_at = Some(chrono::Utc::now().timestamp());
                    *memo.lock_or_recover() = Memos::default();
                    return;
                }
            };
            block_on_guarded(
                &rt,
                &status,
                scan_source_blocking(covers, sources, status.clone(), sid, true, &mut answers),
            );
            *memo.lock_or_recover() = Memos::default();
            changes.scan_ended();
        });
        Ok(())
    }

    /// Launches a scan of all active sources, chained one by one.
    pub fn scan_all(&self) -> Result<()> {
        self.store.check_room(0)?;
        {
            let mut st = self.scan_status.lock_or_recover();
            if st.running {
                return Err(AurisError::Other("un scan est deja en cours".into()));
            }
            *st = ScanStatus {
                running: true,
                source_name: Some("Toutes les sources".into()),
                phase: ScanPhase::Collect,
                ..Default::default()
            };
        }
        let sources: Vec<Source> = self
            .sources
            .list()
            .into_iter()
            // #463 : streaming kinds and the live input have no files to index
            .filter(|s| s.enabled && s.kind.is_scannable())
            .collect();
        let covers = self.covers.clone();
        let mut answers = Answers::of(&covers);
        let mgr = self.sources.clone();
        let status = self.scan_status.clone();
        let memo = self.memo.clone();
        *memo.lock_or_recover() = Memos::default();
        let changes = self.changes.clone();
        changes.scan_started();
        std::thread::spawn(move || {
            let rt = match tokio::runtime::Builder::new_current_thread()
                .enable_all()
                .build()
            {
                Ok(r) => r,
                Err(e) => {
                    changes.scan_ended();
                    let mut st = status.lock_or_recover();
                    st.last_error = Some(e.to_string());
                    st.running = false;
                    st.finished_at = Some(chrono::Utc::now().timestamp());
                    *memo.lock_or_recover() = Memos::default();
                    return;
                }
            };
            let mut left = sources.len();
            for s in sources {
                left -= 1;
                {
                    let mut st = status.lock_or_recover();
                    st.running = true;
                    st.source_id = Some(s.id.clone());
                    st.source_name = Some(s.name.clone());
                }
                block_on_guarded(
                    &rt,
                    &status,
                    scan_source_blocking(
                        covers.clone(),
                        mgr.clone(),
                        status.clone(),
                        s.id.clone(),
                        left == 0,
                        &mut answers,
                    ),
                );
            }
            let mut st = status.lock_or_recover();
            st.running = false;
            st.finished_at = Some(chrono::Utc::now().timestamp());
            *memo.lock_or_recover() = Memos::default();
            drop(st);
            changes.scan_ended();
        });
        Ok(())
    }
}

/// Runs one source scan; a panic (decoder bug on a corrupt file…) is recorded
/// in the status and `running` is released so later scans are not refused (#611).
fn block_on_guarded(
    rt: &tokio::runtime::Runtime,
    status: &Arc<Mutex<ScanStatus>>,
    fut: impl std::future::Future<Output = Result<()>>,
) {
    if let Err(e) = contain(|| rt.block_on(fut)).unwrap_or_else(Err) {
        let mut st = status.lock_or_recover();
        st.running = false;
        st.phase = ScanPhase::Done;
        st.current = None;
        st.errors += 1;
        st.last_error = Some(format!("scan stopped: {e}"));
        st.finished_at = Some(chrono::Utc::now().timestamp());
    }
}

/// Worker count for the parallel probe loop (#319): bounded by the CPU cores.
fn probe_workers() -> usize {
    std::thread::available_parallelism()
        .map(|n| n.get())
        .unwrap_or(4)
        .clamp(2, 8)
}

/// Blocking scan of a source: recursive walk + probe of each audio file. An error
/// is a file that made its reading panic: the others stay unread.
async fn scan_source_blocking(
    covers: Arc<CoverStore>,
    sources: Arc<SourcesManager>,
    status: Arc<Mutex<ScanStatus>>,
    source_id: String,
    // no other source is scanned after this one
    last: bool,
    answers: &mut Answers,
) -> Result<()> {
    let errors = {
        let mut st = status.lock_or_recover();
        st.phase = ScanPhase::Collect;
        st.total = 0;
        st.scanned = 0;
        st.current = None;
        st.errors
    };
    answers.check(&covers)?;
    relink::begins(&covers, &source_id);
    let files: Arc<Mutex<Vec<AudioFile>>> = Arc::default();
    collect_audio(&sources, &source_id, "", 0, &files, &status).await;
    let files = std::mem::take(&mut *files.lock_or_recover());
    let total = files.len();
    let answered = total > 0 && status.lock_or_recover().errors == errors;
    {
        let mut st = status.lock_or_recover();
        st.total = total;
        st.phase = ScanPhase::Probe;
    }
    let resets = answers.resets;
    let mut tell = |(uri, stored): (String, Result<()>)| {
        let mut st = status.lock_or_recover();
        let Err(e) = stored else {
            st.added += 1;
            return;
        };
        st.errors += 1;
        st.last_error = Some(match e {
            // said once in the log, by the store
            AurisError::DiskFull(e) => e,
            e => {
                tracing::warn!("probe {uri}: {e}");
                format!("{uri}: {e}")
            }
        });
        answers.unread.insert(uri);
    };
    // Probe files concurrently (#319): ffprobe runs as a subprocess, so several
    // workers speed up large libraries a lot. Counts stay exact via an atomic.
    let scanned = AtomicUsize::new(0);
    let probes = futures_util::stream::iter(files)
        .map(|(uri, size)| {
            let (covers, sources, status, scanned) = (&covers, &sources, &status, &scanned);
            let sid = &source_id;
            async move {
                let n = scanned.fetch_add(1, Ordering::Relaxed) + 1;
                {
                    let mut st = status.lock_or_recover();
                    st.scanned = n;
                    st.current = Some(uri.clone());
                }
                if n.is_multiple_of(25) {
                    tracing::info!("scan {sid}: {n}/{total}");
                }
                // before the file is read: a full disk refuses all that follow
                let read = match covers.store.check_room(0) {
                    Ok(()) => probe(sources, &uri, size).await,
                    Err(e) => Err(e.into()),
                };
                (uri, read)
            }
        })
        .buffer_unordered(probe_workers());
    let mut probes = std::pin::pin!(probes);
    let mut batch = Batch::new(resets);
    let ended = contain_async(async {
        loop {
            // a file slow to read does not hold back those already read
            match tokio::time::timeout(batch.time_left(), probes.next()).await {
                Ok(Some((_, Ok(file)))) => batch.add(file),
                Ok(Some((uri, Err(e)))) => tell((uri, Err(e))),
                Ok(None) => break,
                Err(_) => {}
            }
            if batch.is_due() {
                batch.store(&covers).into_iter().for_each(&mut tell);
            }
            if covers.resets() != resets {
                break;
            }
        }
    })
    .await;
    // also when a file has made its reading panic
    batch.store(&covers).into_iter().for_each(&mut tell);
    ended?;
    answers.check(&covers)?;
    // not earlier: a file that stops the scan leaves others unread
    let read = match answered {
        true => answers.add(&covers, &source_id),
        false => Ok(()),
    };
    // a restored track can be in a source that is still to be scanned
    let linked = match last {
        true => read.and_then(|()| relink::link_waiting(&covers, &sources, answers)),
        false => read,
    };
    // all of them, even if one fails
    let settled = groups::regroup(&*covers.store, 0).map(drop);
    let settled = linked.and(settled).and(covers.sweep());
    let mut st = status.lock_or_recover();
    if let Err(e) = settled {
        tracing::warn!("scan {source_id}: not finished: {e}");
        st.last_error = Some(e.to_string());
    }
    st.phase = ScanPhase::Done;
    st.current = None;
    st.running = false;
    st.finished_at = Some(chrono::Utc::now().timestamp());
    tracing::info!(
        "scan {source_id} termine: {} ajoutes, {} erreurs",
        st.added,
        st.errors
    );
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn lib_with_panicking_file() -> (std::path::PathBuf, Library, String) {
        let root = std::env::temp_dir().join(format!(
            "auris-scanpanic-{}-{}",
            std::process::id(),
            chrono::Utc::now().timestamp_nanos_opt().unwrap_or(0)
        ));
        let base = root.join("music");
        std::fs::create_dir_all(&base).unwrap();
        std::fs::write(base.join("PANIC.flac"), b"x").unwrap();
        let src = Source::new_local("t", base.to_str().unwrap());
        let id = src.id.clone();
        let mgr = Arc::new(SourcesManager::new(vec![src]).unwrap());
        (
            root.clone(),
            Library::open(&root.join("db"), mgr).unwrap(),
            id,
        )
    }

    fn wait_idle(lib: &Library) -> ScanStatus {
        for _ in 0..100 {
            let st = lib.scan_status();
            if !st.running {
                return st;
            }
            std::thread::sleep(std::time::Duration::from_millis(50));
        }
        lib.scan_status()
    }

    #[test]
    fn panic_in_scan_source_releases_running() {
        let (root, lib, id) = lib_with_panicking_file();
        lib.scan_source(&id).unwrap();
        let st = wait_idle(&lib);
        assert!(!st.running, "running stuck after panic: {st:?}");
        assert!(st.last_error.is_some());
        // The next scan must be accepted, not "already running".
        assert!(lib.scan_source(&id).is_ok());
        let _ = wait_idle(&lib);
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn panic_in_scan_all_releases_running() {
        let (root, lib, _id) = lib_with_panicking_file();
        lib.scan_all().unwrap();
        let st = wait_idle(&lib);
        assert!(!st.running, "running stuck after panic: {st:?}");
        assert!(lib.scan_all().is_ok());
        let _ = wait_idle(&lib);
        let _ = std::fs::remove_dir_all(&root);
    }

    /// With the hook of the server, in a process of its own: a scan that is not
    /// contained would stop it (#1129).
    #[test]
    fn a_panic_in_a_scan_does_not_stop_the_server_1129() {
        const CHILD: &str = "AURIS_TEST_SCAN_PANIC";
        if std::env::var_os(CHILD).is_some() {
            auris_core::abort_on_panic();
            panic_in_scan_source_releases_running();
            panic_in_scan_all_releases_running();
            return;
        }
        let name = "scan::tests::a_panic_in_a_scan_does_not_stop_the_server_1129";
        let child = std::process::Command::new(std::env::current_exe().unwrap())
            .args(["--exact", name, "--nocapture"])
            .env(CHILD, "1")
            .output()
            .unwrap();
        assert!(child.status.success(), "{child:?}");
        assert!(String::from_utf8_lossy(&child.stderr).contains("simulated probe panic"));
    }

    #[test]
    fn library_still_answers_after_a_panic_in_a_lock_holder_615() {
        let (root, lib, id) = lib_with_panicking_file();
        let (memo, status) = (lib.memo.clone(), lib.scan_status.clone());
        let holder = std::thread::spawn(move || {
            let _memo = memo.lock().unwrap();
            let _status = status.lock().unwrap();
            panic!("simulated poison");
        });
        assert!(holder.join().is_err());
        assert!(lib.memo.is_poisoned() && lib.scan_status.is_poisoned());

        assert!(!lib.scan_status().running);
        assert!(lib.tracks().is_empty());
        assert!(lib.albums().is_empty());
        lib.invalidate();
        assert!(lib.scan_source(&id).is_ok());
        assert!(!wait_idle(&lib).running);
        let _ = std::fs::remove_dir_all(&root);
    }
}
