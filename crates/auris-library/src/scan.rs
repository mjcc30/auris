//! Source scanning: background threads, progress status, directory walk and
//! parallel probe loop.

use std::sync::{Arc, Mutex};

use auris_core::{AurisError, Result, Source};
use auris_sources::{SourcesManager, make_uri};
use futures_util::StreamExt;

use crate::{Library, Memos, probe_and_store};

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
        self.scan_status.lock().unwrap().clone()
    }

    /// Launches a background scan for one source. Returns immediately.
    pub fn scan_source(&self, source_id: &str) -> Result<()> {
        {
            let mut st = self.scan_status.lock().unwrap();
            if st.running {
                return Err(AurisError::Other("un scan est deja en cours".into()));
            }
            st.running = true;
            st.source_id = Some(source_id.to_string());
            st.source_name = self.sources.get(source_id).map(|s| s.name);
            st.scanned = 0;
            st.added = 0;
            st.errors = 0;
            st.last_error = None;
            st.finished_at = None;
            st.total = 0;
            st.phase = ScanPhase::Collect;
            st.current = None;
        }
        let db = self.db.clone();
        let sources = self.sources.clone();
        let status = self.scan_status.clone();
        let sid = source_id.to_string();
        let memo = self.memo.clone();
        *memo.lock().unwrap() = Memos::default();
        std::thread::spawn(move || {
            let rt = match tokio::runtime::Builder::new_current_thread()
                .enable_all()
                .build()
            {
                Ok(r) => r,
                Err(e) => {
                    status.lock().unwrap().last_error = Some(e.to_string());
                    status.lock().unwrap().running = false;
                    status.lock().unwrap().finished_at = Some(chrono::Utc::now().timestamp());
                    *memo.lock().unwrap() = Memos::default();
                    return;
                }
            };
            rt.block_on(scan_source_blocking(db, sources, status, sid));
            *memo.lock().unwrap() = Memos::default();
        });
        Ok(())
    }

    /// Launches a scan of all active sources, chained one by one.
    pub fn scan_all(&self) -> Result<()> {
        {
            let mut st = self.scan_status.lock().unwrap();
            if st.running {
                return Err(AurisError::Other("un scan est deja en cours".into()));
            }
            st.running = true;
            st.source_id = None;
            st.source_name = Some("Toutes les sources".into());
            st.scanned = 0;
            st.added = 0;
            st.errors = 0;
            st.last_error = None;
            st.finished_at = None;
            st.total = 0;
            st.phase = ScanPhase::Collect;
            st.current = None;
        }
        let sources: Vec<Source> = self
            .sources
            .list()
            .into_iter()
            // #463 : streaming kinds and the live input have no files to index
            .filter(|s| s.enabled && s.kind.is_scannable())
            .collect();
        let db = self.db.clone();
        let mgr = self.sources.clone();
        let status = self.scan_status.clone();
        let memo = self.memo.clone();
        *memo.lock().unwrap() = Memos::default();
        std::thread::spawn(move || {
            let rt = match tokio::runtime::Builder::new_current_thread()
                .enable_all()
                .build()
            {
                Ok(r) => r,
                Err(e) => {
                    let mut st = status.lock().unwrap();
                    st.last_error = Some(e.to_string());
                    st.running = false;
                    st.finished_at = Some(chrono::Utc::now().timestamp());
                    *memo.lock().unwrap() = Memos::default();
                    return;
                }
            };
            for s in sources {
                {
                    let mut st = status.lock().unwrap();
                    st.running = true;
                    st.source_id = Some(s.id.clone());
                    st.source_name = Some(s.name.clone());
                }
                rt.block_on(scan_source_blocking(
                    db.clone(),
                    mgr.clone(),
                    status.clone(),
                    s.id.clone(),
                ));
            }
            let mut st = status.lock().unwrap();
            st.running = false;
            st.finished_at = Some(chrono::Utc::now().timestamp());
            *memo.lock().unwrap() = Memos::default();
        });
        Ok(())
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
    db: sled::Db,
    sources: Arc<SourcesManager>,
    status: Arc<Mutex<ScanStatus>>,
    source_id: String,
) {
    {
        let mut st = status.lock().unwrap();
        st.phase = ScanPhase::Collect;
        st.total = 0;
        st.scanned = 0;
        st.current = None;
    }
    let uris: Arc<Mutex<Vec<String>>> = Arc::new(Mutex::new(Vec::new()));
    collect_audio(&sources, &source_id, "", 0, &uris, &status).await;
    let uris = std::mem::take(&mut *uris.lock().unwrap());
    let total = uris.len();
    {
        let mut st = status.lock().unwrap();
        st.total = total;
        st.phase = ScanPhase::Probe;
    }
    // Probe files concurrently (#319): ffprobe runs as a subprocess, so several
    // workers speed up large libraries a lot. Counts stay exact via an atomic.
    let workers = probe_workers();
    let scanned = Arc::new(std::sync::atomic::AtomicUsize::new(0));
    futures_util::stream::iter(uris)
        .for_each_concurrent(workers, |uri| {
            let db = db.clone();
            let sources = sources.clone();
            let status = status.clone();
            let scanned = scanned.clone();
            let sid = source_id.clone();
            async move {
                {
                    let st = status.lock().unwrap();
                    if !st.running {
                        return; // cancelled
                    }
                }
                let n = scanned.fetch_add(1, std::sync::atomic::Ordering::Relaxed) + 1;
                {
                    let mut st = status.lock().unwrap();
                    st.scanned = n;
                    st.current = Some(uri.clone());
                }
                if n.is_multiple_of(25) {
                    tracing::info!("scan {sid}: {n}/{total}");
                }
                if let Err(e) = probe_and_store(&db, &sources, &uri).await {
                    tracing::warn!("probe {uri}: {e}");
                    let mut st = status.lock().unwrap();
                    st.errors += 1;
                    st.last_error = Some(format!("{uri}: {e}"));
                } else {
                    status.lock().unwrap().added += 1;
                }
            }
        })
        .await;
    let mut st = status.lock().unwrap();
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

/// Recursive walk of a source, collects the URIs of audio files.
/// Subdirectories are walked concurrently and `total` grows as files are
/// discovered, so the UI can show live progress during this phase (#319).
async fn collect_audio(
    sources: &Arc<SourcesManager>,
    source_id: &str,
    path: &str,
    depth: usize,
    out: &Arc<Mutex<Vec<String>>>,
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
            out.lock().unwrap().push(make_uri(source_id, &p));
            status.lock().unwrap().total += 1;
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
