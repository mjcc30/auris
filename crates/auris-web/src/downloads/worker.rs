//! Background copy of the queued jobs.

use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{Duration, Instant};

use super::paths::{music_folder, safe_join};
use super::{DOWNLOADS_SUBDIR, DownloadJob, DownloadsHub, JobStatus, create_below, require_folder};
use crate::AppState;
use auris_core::{MutexExt, contain_async};
use auris_sources::{blocking, folder_answers};

/// Copy block size.
const CHUNK: usize = 256 * 1024;
/// Largest download: a live stream never ends and would fill the disk (#609).
const MAX_BYTES: u64 = 2 * 1024 * 1024 * 1024;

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
            if hub.cancel.lock_or_recover().contains(&job.id) {
                hub.update(&job.id, |j| {
                    j.status = JobStatus::Cancelled;
                    j.finished_at = Some(chrono::Utc::now().timestamp());
                });
                hub.cancel.lock_or_recover().remove(&job.id);
                continue;
            }
            hub.update(&job.id, |j| {
                j.status = JobStatus::Active;
                j.error = None;
            });
            let Some(folder) = music_folder(&state) else {
                hub.update(&job.id, |j| {
                    j.status = JobStatus::Error;
                    j.error = Some(
                        "aucune source locale active : ajoutez un dossier musique dans Sources"
                            .into(),
                    );
                });
                continue;
            };
            // the job is queued again at each start: a panic that stopped Auris
            // would come back with it (#1129)
            if let Err(e) = contain_async(run_job(&state, &hub, &job, &folder)).await {
                hub.update(&job.id, |j| {
                    j.status = JobStatus::Error;
                    j.error = Some(e.to_string());
                });
            }
        }
    });
}

async fn run_job(state: &AppState, hub: &Arc<DownloadsHub>, job: &DownloadJob, folder: &Path) {
    let id = job.id.clone();
    let uri = job.uri.clone();
    let file_name = job.file_name.clone();
    let dest = folder.to_path_buf();
    if let Err(e) = folder_answers(folder).await {
        hub.update(&id, |j| {
            j.status = JobStatus::Error;
            j.error = Some(e.to_string());
        });
        return;
    }
    let mut reader = match state.sources.open_uri(&uri).await {
        Ok(r) => r,
        Err(e) => {
            hub.update(&id, |j| {
                j.status = JobStatus::Error;
                j.error = Some(format!("open {}: {e}", auris_core::public_link(&uri)));
            });
            return;
        }
    };
    let total = state.sources.stat(&uri).await.ok().and_then(|e| e.size);
    let hub2 = hub.clone();
    let id_c = id.clone();
    let res = blocking(move || {
        copy_job(
            &mut reader,
            &hub2,
            &id_c,
            &dest,
            &file_name,
            total,
            MAX_BYTES,
        )
    })
    .await;

    match res {
        Ok(Ok(path)) => {
            tracing::info!("téléchargement terminé: {}", path.display());
            // rescan library to ingest the file (#116)
            let lib = state.library.clone();
            let _ = blocking(move || lib.scan_all()).await;
        }
        Ok(Err(e)) => {
            if e != "annulé" && e != "pause" {
                // if the disk went away during the copy, say so
                let e = match folder_answers(folder).await {
                    Ok(()) => require_folder(folder).err().unwrap_or(e),
                    Err(hung) => hung.to_string(),
                };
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
                j.error = Some(e.to_string());
            });
        }
    }
}

/// Blocking copy of one job into the downloads folder of `folder`, through a
/// `.part` file.
fn copy_job(
    reader: &mut dyn Read,
    hub: &DownloadsHub,
    id: &str,
    folder: &Path,
    file_name: &str,
    total: Option<u64>,
    max_bytes: u64,
) -> Result<PathBuf, String> {
    let root = &create_below(folder, DOWNLOADS_SUBDIR)?;
    let part = safe_join(root, &format!(".{id}.part")).ok_or("id de job invalide")?;
    {
        let mut s = hub.state.lock_or_recover();
        if let Some(j) = s.jobs.iter_mut().find(|j| j.id == id) {
            j.total_bytes = total;
        }
    }
    // the reader starts at the first byte: a partial file left by a pause, a
    // restart or an error is written again, not appended to
    let mut out = std::fs::File::create(&part).map_err(|e| format!("open part: {e}"))?;
    let mut done = 0u64;
    let mut buf = vec![0u8; CHUNK];
    let mut last_save = Instant::now();
    loop {
        if hub.cancel.lock_or_recover().contains(id) {
            hub.cancel.lock_or_recover().remove(id);
            let _ = std::fs::remove_file(&part);
            let mut s = hub.state.lock_or_recover();
            if let Some(j) = s.jobs.iter_mut().find(|j| j.id == id) {
                j.status = JobStatus::Cancelled;
                j.finished_at = Some(chrono::Utc::now().timestamp());
            }
            drop(s);
            hub.save();
            return Err("annulé".into());
        }
        if hub.pause.lock_or_recover().contains(id) {
            hub.pause.lock_or_recover().remove(id);
            let mut s = hub.state.lock_or_recover();
            if let Some(j) = s.jobs.iter_mut().find(|j| j.id == id) {
                j.status = JobStatus::Paused;
            }
            drop(s);
            hub.save();
            hub.notify.notify_one();
            return Err("pause".into());
        }
        let n = reader.read(&mut buf).map_err(|e| format!("read: {e}"))?;
        if n == 0 {
            break;
        }
        // a declared size over the cap is refused before anything is written
        if total.unwrap_or(0).max(done + n as u64) > max_bytes {
            drop(out);
            let _ = std::fs::remove_file(&part);
            return Err(
                "plus de 2 Go (flux en direct ou fichier trop gros) : téléchargement arrêté, \
                 fichier partiel supprimé"
                    .into(),
            );
        }
        out.write_all(&buf[..n])
            .map_err(|e| format!("write: {e}"))?;
        done += n as u64;
        {
            let mut s = hub.state.lock_or_recover();
            if let Some(j) = s.jobs.iter_mut().find(|j| j.id == id) {
                j.done_bytes = done;
            }
        }
        if last_save.elapsed() > Duration::from_millis(800) {
            hub.save();
            last_save = Instant::now();
        }
    }
    out.flush().map_err(|e| format!("flush: {e}"))?;
    drop(out);
    // final name without collision
    let mut final_path = safe_join(root, file_name).ok_or("nom de fichier invalide")?;
    let mut n = 1;
    while final_path.exists() {
        let stem = file_name
            .rsplit_once('.')
            .map(|(s, _)| s)
            .unwrap_or(file_name);
        let ext = file_name.rsplit('.').next().unwrap_or("");
        let candidate = if ext.is_empty() || ext == file_name {
            format!("{file_name} ({n})")
        } else {
            format!("{stem} ({n}).{ext}")
        };
        final_path = safe_join(root, &candidate).ok_or("nom de fichier invalide")?;
        n += 1;
    }
    std::fs::rename(&part, &final_path).map_err(|e| format!("rename: {e}"))?;
    let mut s = hub.state.lock_or_recover();
    if let Some(j) = s.jobs.iter_mut().find(|j| j.id == id) {
        j.status = JobStatus::Done;
        j.done_bytes = j.total_bytes.unwrap_or(done);
        j.finished_at = Some(chrono::Utc::now().timestamp());
    }
    drop(s);
    hub.save();
    Ok(final_path)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Copies a `len`-byte stream of undeclared size with a 1 MiB cap.
    fn copy(len: u64) -> (Result<PathBuf, String>, usize) {
        let dir = std::env::temp_dir().join(format!("auris-dl-cap-{}", uuid::Uuid::new_v4()));
        let root = dir.join("root");
        std::fs::create_dir_all(&root).unwrap();
        let hub = DownloadsHub::new(&dir);
        let mut stream = std::io::repeat(0).take(len);
        let res = copy_job(&mut stream, &hub, "id", &root, "a.mp3", None, 1 << 20);
        let files = std::fs::read_dir(root.join(DOWNLOADS_SUBDIR))
            .unwrap()
            .count();
        let _ = std::fs::remove_dir_all(&dir);
        (res, files)
    }

    #[test]
    fn unknown_size_over_the_cap_fails_and_leaves_no_file() {
        let (res, files) = copy(4 << 20);
        assert!(res.unwrap_err().contains("2 Go"));
        assert_eq!(files, 0);
    }

    #[test]
    fn declared_size_over_the_cap_is_refused() {
        let dir = std::env::temp_dir().join(format!("auris-dl-cap-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&dir).unwrap();
        let hub = DownloadsHub::new(&dir);
        let mut stream = std::io::repeat(0).take(16);
        let res = copy_job(
            &mut stream,
            &hub,
            "id",
            &dir,
            "a.mp3",
            Some(2 << 20),
            1 << 20,
        );
        assert!(res.unwrap_err().contains("2 Go"));
        assert!(!dir.join(DOWNLOADS_SUBDIR).join(".id.part").exists());
        let _ = std::fs::remove_dir_all(&dir);
    }

    // The reader starts at the first byte again: keeping the partial file
    // would write its bytes twice.
    #[test]
    fn a_partial_file_is_written_again_from_the_start() {
        let dir = std::env::temp_dir().join(format!("auris-dl-part-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(dir.join(DOWNLOADS_SUBDIR)).unwrap();
        std::fs::write(dir.join(DOWNLOADS_SUBDIR).join(".id.part"), [1; 5]).unwrap();
        let hub = DownloadsHub::new(&dir);
        let mut stream = std::io::repeat(0).take(16);
        let path = copy_job(&mut stream, &hub, "id", &dir, "a.mp3", None, 1 << 20).unwrap();
        assert_eq!(std::fs::read(path).unwrap(), [0; 16]);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn unknown_size_under_the_cap_is_downloaded() {
        let (res, files) = copy(1 << 20);
        assert!(res.is_ok());
        assert_eq!(files, 1);
    }
}
