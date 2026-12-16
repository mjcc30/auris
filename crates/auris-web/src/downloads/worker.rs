//! Background copy of the queued jobs.

use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use super::paths::safe_join;
use super::{DownloadJob, DownloadsHub, JobStatus, Persisted, local_downloads_root};
use crate::AppState;

/// Copy block size.
const CHUNK: usize = 256 * 1024;

/// Background task: processes the queue (one job at a time), resumed on restart.
pub fn spawn_worker(state: AppState, hub: Arc<DownloadsHub>) {
    tokio::spawn(async move {
        hub.reset_active_to_queued();
        loop {
            let Some(job) = hub.next_queued() else {
                hub.notify.notified().await;
                continue;
            };
            // re-check cancellation between two jobs
            if hub.cancel.lock().unwrap().contains(&job.id) {
                hub.update(&job.id, |j| {
                    j.status = JobStatus::Cancelled;
                    j.finished_at = Some(chrono::Utc::now().timestamp());
                });
                hub.cancel.lock().unwrap().remove(&job.id);
                continue;
            }
            hub.update(&job.id, |j| {
                j.status = JobStatus::Active;
                j.error = None;
            });
            let Some(root) = local_downloads_root(&state) else {
                hub.update(&job.id, |j| {
                    j.status = JobStatus::Error;
                    j.error = Some(
                        "aucune source locale active : ajoutez un dossier musique dans Sources"
                            .into(),
                    );
                });
                continue;
            };
            run_job(&state, &hub, &job, &root).await;
        }
    });
}

async fn run_job(state: &AppState, hub: &DownloadsHub, job: &DownloadJob, root: &Path) {
    let id = job.id.clone();
    let uri = job.uri.clone();
    let file_name = job.file_name.clone();
    let root = root.to_path_buf();
    let mut reader = match state.sources.open_uri(&uri).await {
        Ok(r) => r,
        Err(e) => {
            hub.update(&id, |j| {
                j.status = JobStatus::Error;
                j.error = Some(format!("open {uri}: {e}"));
            });
            return;
        }
    };
    let total = state.sources.stat(&uri).await.ok().and_then(|e| e.size);
    let hub2 = hub.state.clone();
    let persist = hub.persist_path.clone();
    let pause = hub.pause.clone();
    let cancel = hub.cancel.clone();
    let notify = hub.notify.clone();
    let id_c = id.clone();
    let res = tokio::task::spawn_blocking(move || -> Result<PathBuf, String> {
        let id = id_c;
        std::fs::create_dir_all(&root).map_err(|e| format!("mkdir: {e}"))?;
        let part = safe_join(&root, &format!(".{id}.part")).ok_or("id de job invalide")?;
        let total = total;
        {
            let mut s = hub2.lock().unwrap();
            if let Some(j) = s.jobs.iter_mut().find(|j| j.id == id) {
                j.total_bytes = total;
            }
        }
        let mut out = std::fs::OpenOptions::new()
            .create(true)
            .append(true)
            .open(&part)
            .map_err(|e| format!("open part: {e}"))?;
        let mut done = out.metadata().map(|m| m.len()).unwrap_or(0);
        {
            let mut s = hub2.lock().unwrap();
            if let Some(j) = s.jobs.iter_mut().find(|j| j.id == id) {
                j.done_bytes = done;
            }
        }
        let mut buf = vec![0u8; CHUNK];
        let mut last_save = Instant::now();
        loop {
            if cancel.lock().unwrap().contains(&id) {
                cancel.lock().unwrap().remove(&id);
                let _ = std::fs::remove_file(&part);
                let mut s = hub2.lock().unwrap();
                if let Some(j) = s.jobs.iter_mut().find(|j| j.id == id) {
                    j.status = JobStatus::Cancelled;
                    j.finished_at = Some(chrono::Utc::now().timestamp());
                }
                drop(s);
                save_persisted(&persist, &hub2);
                return Err("annulé".into());
            }
            if pause.lock().unwrap().contains(&id) {
                pause.lock().unwrap().remove(&id);
                let mut s = hub2.lock().unwrap();
                if let Some(j) = s.jobs.iter_mut().find(|j| j.id == id) {
                    j.status = JobStatus::Paused;
                }
                drop(s);
                save_persisted(&persist, &hub2);
                notify.notify_one();
                return Err("pause".into());
            }
            let n = reader.read(&mut buf).map_err(|e| format!("read: {e}"))?;
            if n == 0 {
                break;
            }
            out.write_all(&buf[..n])
                .map_err(|e| format!("write: {e}"))?;
            done += n as u64;
            {
                let mut s = hub2.lock().unwrap();
                if let Some(j) = s.jobs.iter_mut().find(|j| j.id == id) {
                    j.done_bytes = done;
                }
            }
            if last_save.elapsed() > Duration::from_millis(800) {
                save_persisted(&persist, &hub2);
                last_save = Instant::now();
            }
        }
        out.flush().map_err(|e| format!("flush: {e}"))?;
        drop(out);
        // final name without collision
        let mut final_path = safe_join(&root, &file_name).ok_or("nom de fichier invalide")?;
        let mut n = 1;
        while final_path.exists() {
            let stem = file_name
                .rsplit_once('.')
                .map(|(s, _)| s)
                .unwrap_or(&file_name);
            let ext = file_name.rsplit('.').next().unwrap_or("");
            let candidate = if ext.is_empty() || ext == file_name {
                format!("{file_name} ({n})")
            } else {
                format!("{stem} ({n}).{ext}")
            };
            final_path = safe_join(&root, &candidate).ok_or("nom de fichier invalide")?;
            n += 1;
        }
        std::fs::rename(&part, &final_path).map_err(|e| format!("rename: {e}"))?;
        let mut s = hub2.lock().unwrap();
        if let Some(j) = s.jobs.iter_mut().find(|j| j.id == id) {
            j.status = JobStatus::Done;
            j.done_bytes = j.total_bytes.unwrap_or(done);
            j.finished_at = Some(chrono::Utc::now().timestamp());
        }
        drop(s);
        save_persisted(&persist, &hub2);
        Ok(final_path)
    })
    .await;

    match res {
        Ok(Ok(path)) => {
            tracing::info!("téléchargement terminé: {}", path.display());
            // rescan library to ingest the file (#116)
            let lib = state.library.clone();
            let _ = tokio::task::spawn_blocking(move || lib.scan_all()).await;
        }
        Ok(Err(e)) => {
            if e != "annulé" && e != "pause" {
                tracing::warn!("téléchargement {id} en erreur: {e}");
                hub.update(&id, |j| {
                    j.status = JobStatus::Error;
                    j.error = Some(e);
                });
            }
        }
        Err(e) => {
            hub.update(&id, |j| {
                j.status = JobStatus::Error;
                j.error = Some(format!("join: {e}"));
            });
        }
    }
}

fn save_persisted(persist_path: &Path, state: &Arc<Mutex<Persisted>>) {
    let s = state.lock().unwrap();
    if let Ok(txt) = serde_json::to_string_pretty(&*s) {
        let _ = std::fs::write(persist_path, txt);
    }
}
