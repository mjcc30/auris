//! Source scanning: background threads, progress status, directory walk and
//! parallel probe loop.

use std::sync::{Arc, Mutex};

use auris_core::{AurisError, MutexExt, Result, Source, contain};
use auris_sources::{SourcesManager, make_uri};
use futures_util::StreamExt;

use crate::covers::CoverStore;
use crate::index::probe_and_store;
use crate::relink::{self, Answers};
use crate::{Library, Memos, groups, se};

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
        self.db.check().map_err(se)?;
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
                scan_source_blocking(
                    covers,
                    sources,
                    status.clone(),
                    sid,
                    true,
                    &mut Answers::default(),
                ),
            );
            *memo.lock_or_recover() = Memos::default();
            changes.scan_ended();
        });
        Ok(())
    }

    /// Launches a scan of all active sources, chained one by one.
    pub fn scan_all(&self) -> Result<()> {
        self.db.check().map_err(se)?;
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
            let mut answers = Answers::default();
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
    fut: impl std::future::Future<Output = ()>,
) {
    if let Err(e) = contain(|| rt.block_on(fut)) {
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

/// Concurrency of the directory walk (#319).
const COLLECT_CONCURRENCY: usize = 8;

/// Blocking scan of a source: recursive walk + probe of each audio file.
async fn scan_source_blocking(
    covers: Arc<CoverStore>,
    sources: Arc<SourcesManager>,
    status: Arc<Mutex<ScanStatus>>,
    source_id: String,
    // no other source is scanned after this one
    last: bool,
    answers: &mut Answers,
) {
    let errors = {
        let mut st = status.lock_or_recover();
        st.phase = ScanPhase::Collect;
        st.total = 0;
        st.scanned = 0;
        st.current = None;
        st.errors
    };
    relink::begins(&covers.db, &source_id);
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
    // Probe files concurrently (#319): ffprobe runs as a subprocess, so several
    // workers speed up large libraries a lot. Counts stay exact via an atomic.
    let workers = probe_workers();
    let scanned = Arc::new(std::sync::atomic::AtomicUsize::new(0));
    let unread = Mutex::new(&mut answers.unread);
    futures_util::stream::iter(files)
        .for_each_concurrent(workers, |(uri, size)| {
            let covers = covers.clone();
            let sources = sources.clone();
            let status = status.clone();
            let scanned = scanned.clone();
            let sid = source_id.clone();
            let unread = &unread;
            async move {
                {
                    let st = status.lock_or_recover();
                    if !st.running {
                        return; // cancelled
                    }
                }
                let n = scanned.fetch_add(1, std::sync::atomic::Ordering::Relaxed) + 1;
                {
                    let mut st = status.lock_or_recover();
                    st.scanned = n;
                    st.current = Some(uri.clone());
                }
                if n.is_multiple_of(25) {
                    tracing::info!("scan {sid}: {n}/{total}");
                }
                // before the file is read: a full disk refuses all that follow
                let stored = match covers.db.check() {
                    Ok(()) => probe_and_store(&covers, &sources, &uri, size).await,
                    Err(e) => Err(se(e)),
                };
                let mut st = status.lock_or_recover();
                match stored {
                    Ok(()) => st.added += 1,
                    Err(e) => {
                        unread.lock_or_recover().insert(uri.clone());
                        st.errors += 1;
                        st.last_error = Some(match e {
                            // said once in the log, by the index
                            AurisError::DiskFull(e) => e,
                            e => {
                                tracing::warn!("probe {uri}: {e}");
                                format!("{uri}: {e}")
                            }
                        });
                    }
                }
            }
        })
        .await;
    // not earlier: a file that stops the scan leaves others unread
    let read = match answered {
        true => answers.add(&covers.db, &source_id),
        false => Ok(()),
    };
    // a restored track can be in a source that is still to be scanned
    let linked = match last {
        true => read.and_then(|()| relink::link_waiting(&covers, &sources, answers)),
        false => read,
    };
    // all of them, even if one fails
    let settled = groups::regroup(&covers, 0).map(drop);
    let settled = linked.and(settled).and(covers.settle());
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
}

/// URI and size in bytes of a file.
type AudioFile = (String, Option<u64>);

/// Recursive walk of a source, collects its audio files.
/// Subdirectories are walked concurrently and `total` grows as files are
/// discovered, so the UI can show live progress during this phase (#319).
async fn collect_audio(
    sources: &Arc<SourcesManager>,
    source_id: &str,
    path: &str,
    depth: usize,
    out: &Arc<Mutex<Vec<AudioFile>>>,
    status: &Arc<Mutex<ScanStatus>>,
) {
    if depth > 12 {
        return;
    }
    let uri = make_uri(source_id, path);
    let entries = match sources.browse(&uri).await {
        Ok(e) => e,
        Err(e) => {
            tracing::warn!("browse {uri}: {e}");
            // below the root, a folder refused to Auris (`lost+found`) is no
            // error of each scan; one that does not answer is (#1011)
            let refused = std::io::ErrorKind::PermissionDenied;
            if depth == 0 || !matches!(&e, AurisError::Io(e) if e.kind() == refused) {
                let mut st = status.lock_or_recover();
                st.errors += 1;
                st.last_error = Some(e.to_string());
            }
            return;
        }
    };
    let mut dirs: Vec<String> = Vec::new();
    for e in entries {
        if e.is_dir {
            let p = if path.is_empty() {
                e.name.clone()
            } else {
                format!("{path}/{}", e.name)
            };
            dirs.push(p);
        } else if e.is_audio {
            let p = format!("{path}/{}", e.name);
            let p = p.trim_start_matches('/').to_string();
            out.lock_or_recover()
                .push((make_uri(source_id, &p), e.size));
            status.lock_or_recover().total += 1;
        }
    }
    futures_util::stream::iter(dirs)
        .for_each_concurrent(COLLECT_CONCURRENCY, |p| {
            let sources = sources.clone();
            let out = out.clone();
            let status = status.clone();
            async move {
                collect_audio(&sources, source_id, &p, depth + 1, &out, &status).await;
            }
        })
        .await;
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
