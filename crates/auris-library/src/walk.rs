//! Walk of the folders of a source, before a scan reads the files.

use std::sync::{Arc, Mutex};

use auris_core::{AurisError, MutexExt};
use auris_sources::{SourcesManager, make_uri};
use futures_util::StreamExt;

use crate::scan::ScanStatus;

/// Concurrency of the directory walk (#319).
const COLLECT_CONCURRENCY: usize = 8;

/// URI and size in bytes of a file.
pub(crate) type AudioFile = (String, Option<u64>);

/// Recursive walk of a source, collects its audio files.
/// Subdirectories are walked concurrently and `total` grows as files are
/// discovered, so the UI can show live progress during this phase (#319).
pub(crate) async fn collect_audio(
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
