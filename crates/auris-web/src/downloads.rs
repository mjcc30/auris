//! Téléchargements offline — #116.
//!
//! Copie un morceau d'une source distante (Internet Archive, Jamendo, Deezer
//! 30 s, YouTube/yt-dlp, SMB, HTTP…) vers le sous-dossier « Téléchargements »
//! de la première source locale, puis rescan de la bibliothèque : le morceau
//! devient rejouable hors-ligne. Les métadonnées embarquées sont conservées
//! (copie d'octets) et le nom de fichier vient des métadonnées de la piste.
//!
//! Les jobs sont persistés dans `<data-dir>/downloads.json` et repris au
//! redémarrage (un job `active` retombe en `queued`, le fichier `.part` est
//! repris en append). Un seul téléchargement à la fois, progression en polling
//! via `GET /api/downloads`.

use std::collections::HashSet;
use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use auris_core::{AurisError, Track};
use axum::extract::{Path as AxumPath, State};
use axum::Json;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use tokio::sync::Notify;

use crate::{ApiResult, AppState};

/// Sous-dossier « Téléchargements » créé dans la première source locale.
pub const DOWNLOADS_SUBDIR: &str = "Téléchargements";
/// Taille des blocs de copie.
const CHUNK: usize = 256 * 1024;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum JobStatus {
    Queued,
    Active,
    Paused,
    Done,
    Error,
    Cancelled,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DownloadJob {
    pub id: String,
    pub uri: String,
    pub source_id: String,
    pub title: String,
    pub artist: String,
    pub album: String,
    pub file_name: String,
    pub status: JobStatus,
    pub total_bytes: Option<u64>,
    pub done_bytes: u64,
    pub error: Option<String>,
    pub created_at: i64,
    pub finished_at: Option<i64>,
}

impl DownloadJob {
    pub fn progress(&self) -> Option<f64> {
        match self.total_bytes {
            Some(t) if t > 0 => Some((self.done_bytes as f64 / t as f64 * 100.0).min(100.0)),
            _ => None,
        }
    }
}

#[derive(Debug, Serialize, Deserialize, Default)]
struct Persisted {
    #[serde(default)]
    jobs: Vec<DownloadJob>,
}

/// Hub des téléchargements : état partagé + persistance + signaux pause/cancel.
pub struct DownloadsHub {
    state: Arc<Mutex<Persisted>>,
    notify: Arc<Notify>,
    persist_path: PathBuf,
    pause: Arc<Mutex<HashSet<String>>>,
    cancel: Arc<Mutex<HashSet<String>>>,
}

impl DownloadsHub {
    pub fn new(data_dir: &Path) -> Self {
        let persist_path = data_dir.join("downloads.json");
        let state = std::fs::read_to_string(&persist_path)
            .ok()
            .and_then(|s| serde_json::from_str::<Persisted>(&s).ok())
            .unwrap_or_default();
        DownloadsHub {
            state: Arc::new(Mutex::new(state)),
            notify: Arc::new(Notify::new()),
            persist_path,
            pause: Arc::new(Mutex::new(HashSet::new())),
            cancel: Arc::new(Mutex::new(HashSet::new())),
        }
    }

    fn save(&self) {
        let s = self.state.lock().unwrap();
        if let Ok(txt) = serde_json::to_string_pretty(&*s) {
            let _ = std::fs::write(&self.persist_path, txt);
        }
    }

    pub fn list(&self) -> Vec<DownloadJob> {
        self.state.lock().unwrap().jobs.clone()
    }

    /// Passe les jobs `active` (crash/redémarrage) en `queued` pour reprise.
    pub fn reset_active_to_queued(&self) {
        let mut s = self.state.lock().unwrap();
        for j in s.jobs.iter_mut() {
            if j.status == JobStatus::Active {
                j.status = JobStatus::Queued;
            }
        }
        drop(s);
        self.save();
    }

    fn find(&self, id: &str) -> Option<DownloadJob> {
        self.state
            .lock()
            .unwrap()
            .jobs
            .iter()
            .find(|j| j.id == id)
            .cloned()
    }

    fn update<F: FnOnce(&mut DownloadJob)>(&self, id: &str, f: F) {
        let mut s = self.state.lock().unwrap();
        if let Some(j) = s.jobs.iter_mut().find(|j| j.id == id) {
            f(j);
        }
        drop(s);
        self.save();
    }

    /// Ajoute un job. Erreur si un job actif/queued/done existe déjà pour cet uri.
    pub fn enqueue(&self, job: DownloadJob) -> Result<DownloadJob, AurisError> {
        let mut s = self.state.lock().unwrap();
        if s.jobs.iter().any(|j| {
            j.uri == job.uri
                && matches!(
                    j.status,
                    JobStatus::Queued | JobStatus::Active | JobStatus::Paused | JobStatus::Done
                )
        }) {
            return Err(AurisError::other(format!(
                "ce morceau est déjà en file de téléchargement ou téléchargé ({})",
                job.uri
            )));
        }
        s.jobs.push(job.clone());
        drop(s);
        self.save();
        self.notify.notify_one();
        Ok(job)
    }

    fn next_queued(&self) -> Option<DownloadJob> {
        self.state
            .lock()
            .unwrap()
            .jobs
            .iter()
            .find(|j| j.status == JobStatus::Queued)
            .cloned()
    }

    pub fn pause(&self, id: &str) -> Result<(), AurisError> {
        let j = self
            .find(id)
            .ok_or_else(|| AurisError::other("job introuvable"))?;
        if !matches!(j.status, JobStatus::Queued | JobStatus::Active) {
            return Err(AurisError::other(
                "seul un job en file ou actif peut être mis en pause",
            ));
        }
        self.pause.lock().unwrap().insert(id.to_string());
        if j.status == JobStatus::Queued {
            self.update(id, |j| j.status = JobStatus::Paused);
        }
        Ok(())
    }

    pub fn resume(&self, id: &str) -> Result<(), AurisError> {
        let j = self
            .find(id)
            .ok_or_else(|| AurisError::other("job introuvable"))?;
        if j.status != JobStatus::Paused {
            return Err(AurisError::other("seul un job en pause peut être repris"));
        }
        self.pause.lock().unwrap().remove(id);
        self.update(id, |j| {
            j.status = JobStatus::Queued;
            j.error = None;
        });
        self.notify.notify_one();
        Ok(())
    }

    pub fn retry(&self, id: &str) -> Result<(), AurisError> {
        let j = self
            .find(id)
            .ok_or_else(|| AurisError::other("job introuvable"))?;
        if !matches!(j.status, JobStatus::Error | JobStatus::Cancelled) {
            return Err(AurisError::other(
                "seul un job en erreur ou annulé peut être réessayé",
            ));
        }
        self.cancel.lock().unwrap().remove(id);
        self.update(id, |j| {
            j.status = JobStatus::Queued;
            j.error = None;
            j.done_bytes = 0;
        });
        self.notify.notify_one();
        Ok(())
    }

    pub fn cancel(&self, id: &str) -> Result<(), AurisError> {
        let j = self
            .find(id)
            .ok_or_else(|| AurisError::other("job introuvable"))?;
        if !matches!(
            j.status,
            JobStatus::Queued | JobStatus::Active | JobStatus::Paused
        ) {
            return Err(AurisError::other("job déjà terminé"));
        }
        self.cancel.lock().unwrap().insert(id.to_string());
        if j.status != JobStatus::Active {
            self.update(id, |j| {
                j.status = JobStatus::Cancelled;
                j.finished_at = Some(chrono::Utc::now().timestamp());
            });
        }
        self.notify.notify_one();
        Ok(())
    }

    pub fn remove(&self, id: &str) -> Result<(), AurisError> {
        let mut s = self.state.lock().unwrap();
        let before = s.jobs.len();
        s.jobs.retain(|j| j.id != id);
        if s.jobs.len() == before {
            return Err(AurisError::other("job introuvable"));
        }
        drop(s);
        self.save();
        self.cancel.lock().unwrap().remove(id);
        self.pause.lock().unwrap().remove(id);
        Ok(())
    }
}

/// Racine « Téléchargements » : première source locale active + sous-dossier.
pub fn local_downloads_root(s: &AppState) -> Option<PathBuf> {
    s.sources.list().iter().find_map(|src| {
        if !src.enabled {
            return None;
        }
        match &src.kind {
            auris_core::SourceKind::Local { path } => {
                Some(PathBuf::from(path).join(DOWNLOADS_SUBDIR))
            }
            auris_core::SourceKind::Usb { path } => {
                Some(PathBuf::from(path).join(DOWNLOADS_SUBDIR))
            }
            _ => None,
        }
    })
}

/// Construit un nom de fichier sûr à partir des métadonnées + extension de l'uri.
pub fn sanitize_file_name(artist: &str, title: &str, uri: &str) -> String {
    let ext = uri
        .split(['?', '#'])
        .next()
        .unwrap_or("")
        .rsplit('/')
        .next()
        .unwrap_or("")
        .rsplit_once('.')
        .map(|(_, e)| e)
        .unwrap_or("")
        .chars()
        .filter(|c| c.is_ascii_alphanumeric())
        .take(5)
        .collect::<String>()
        .to_lowercase();
    let base = {
        let a = artist.trim();
        let t = title.trim();
        let s = if a.is_empty() && t.is_empty() {
            "morceau".to_string()
        } else if a.is_empty() {
            t.to_string()
        } else if t.is_empty() {
            a.to_string()
        } else {
            format!("{a} - {t}")
        };
        let clean: String = s
            .chars()
            .map(|c| match c {
                '\\' | '/' | ':' | '*' | '?' | '"' | '<' | '>' | '|' | '!' => '_',
                c => c,
            })
            .collect();
        let clean = clean.trim().trim_matches('.').to_string();
        let mut c: String = clean.chars().take(120).collect();
        if c.is_empty() {
            c = "morceau".into();
        }
        c
    };
    if ext.is_empty() {
        base
    } else {
        format!("{base}.{ext}")
    }
}

/// Joint un nom de fichier sous `root` en refusant toute traversée de
/// répertoires (séparateurs, `..`) — le nom peut venir de l'URL ou du JSON
/// persisté (downloads.json).
fn safe_join(root: &Path, name: &str) -> Option<PathBuf> {
    // rejet explicite cross-platform : Windows traite '' comme séparateur
    if name.contains(char::from(92)) {
        return None;
    }
    let p = Path::new(name);
    let mut it = p.components();
    match (it.next(), it.next()) {
        (Some(std::path::Component::Normal(_)), None) => Some(root.join(name)),
        _ => None,
    }
}

/// Tâche de fond : traite la file (un job à la fois), reprise au redémarrage.
pub fn spawn_worker(state: AppState, hub: Arc<DownloadsHub>) {
    tokio::spawn(async move {
        hub.reset_active_to_queued();
        loop {
            let Some(job) = hub.next_queued() else {
                hub.notify.notified().await;
                continue;
            };
            // re-vérifie l'annulation entre deux jobs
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
        // nom final sans collision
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
            // rescan bibliothèque pour ingérer le fichier (#116)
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

// ---------- endpoints ----------

#[derive(Debug, Deserialize)]
pub struct EnqueueBody {
    pub uri: String,
}

/// `POST /api/downloads` {uri} — met un morceau en file de téléchargement (#116).
pub async fn post_enqueue(
    State(s): State<AppState>,
    Json(b): Json<EnqueueBody>,
) -> ApiResult<Json<DownloadJob>> {
    let uri = b.uri.trim().to_string();
    if uri.is_empty() {
        return Err(AurisError::other("uri requis").into());
    }
    // métadonnées : bibliothèque si la piste y est, sinon stat de la source
    let (title, artist, album, source_id) = match s.library.get_by_uri(&uri) {
        Some(t) => (t.title, t.artist, t.album, t.source_id),
        None => {
            let st = s
                .sources
                .stat(&uri)
                .await
                .map_err(|e| AurisError::other(format!("stat: {e}")))?;
            let name = st
                .name
                .trim_end_matches(|c: char| !c.is_ascii())
                .to_string();
            let sid = auris_sources::parse_src_uri(&uri)
                .map(|(id, _)| id)
                .unwrap_or_default();
            (name, String::new(), String::new(), sid)
        }
    };
    let file_name = sanitize_file_name(&artist, &title, &uri);
    let job = DownloadJob {
        id: uuid::Uuid::new_v4().to_string(),
        uri,
        source_id,
        title,
        artist,
        album,
        file_name,
        status: JobStatus::Queued,
        total_bytes: None,
        done_bytes: 0,
        error: None,
        created_at: chrono::Utc::now().timestamp(),
        finished_at: None,
    };
    let job = s.downloads.enqueue(job)?;
    Ok(Json(job))
}

/// `GET /api/downloads` — liste des jobs (polling UI, avec progression).
pub async fn get_list(State(s): State<AppState>) -> Json<Value> {
    let jobs = s.downloads.list();
    let v: Vec<Value> = jobs
        .iter()
        .map(|j| {
            serde_json::json!({
                "id": j.id, "uri": j.uri, "source_id": j.source_id,
                "title": j.title, "artist": j.artist, "album": j.album,
                "file_name": j.file_name, "status": j.status,
                "total_bytes": j.total_bytes, "done_bytes": j.done_bytes,
                "progress": j.progress(), "error": j.error,
                "created_at": j.created_at, "finished_at": j.finished_at,
            })
        })
        .collect();
    Json(serde_json::json!({ "jobs": v }))
}

#[derive(Debug, Deserialize)]
pub struct ActionBody {
    pub action: String,
}

/// `POST /api/downloads/{id}/action` {action: pause|resume|retry|cancel}.
pub async fn post_action(
    State(s): State<AppState>,
    AxumPath(id): AxumPath<String>,
    Json(b): Json<ActionBody>,
) -> ApiResult<Json<Value>> {
    match b.action.as_str() {
        "pause" => s.downloads.pause(&id)?,
        "resume" => s.downloads.resume(&id)?,
        "retry" => s.downloads.retry(&id)?,
        "cancel" => s.downloads.cancel(&id)?,
        other => return Err(AurisError::other(format!("action inconnue: {other}")).into()),
    }
    let job = s.downloads.list().into_iter().find(|j| j.id == id);
    Ok(Json(serde_json::json!({ "ok": true, "job": job })))
}

/// `DELETE /api/downloads/{id}` — supprime le job (et le fichier téléchargé si terminé).
pub async fn delete_job(
    State(s): State<AppState>,
    AxumPath(id): AxumPath<String>,
) -> ApiResult<Json<Value>> {
    if let Some(j) = s.downloads.list().into_iter().find(|j| j.id == id) {
        if let Some(root) = local_downloads_root(&s) {
            if let Some(part) = safe_join(&root, &format!(".{id}.part")) {
                let _ = std::fs::remove_file(part);
            }
            if j.status == JobStatus::Done {
                if let Some(f) = safe_join(&root, &j.file_name) {
                    let _ = std::fs::remove_file(f);
                }
            }
        }
    }
    s.downloads.remove(&id)?;
    Ok(Json(serde_json::json!({ "ok": true })))
}

/// Extrait les métadonnées d'une piste pour le nom de fichier (test).
pub fn job_from_track(t: &Track) -> DownloadJob {
    DownloadJob {
        id: uuid::Uuid::new_v4().to_string(),
        file_name: sanitize_file_name(&t.artist, &t.title, &t.uri),
        uri: t.uri.clone(),
        source_id: t.source_id.clone(),
        title: t.title.clone(),
        artist: t.artist.clone(),
        album: t.album.clone(),
        status: JobStatus::Queued,
        total_bytes: None,
        done_bytes: 0,
        error: None,
        created_at: chrono::Utc::now().timestamp(),
        finished_at: None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sanitize_strips_forbidden_chars() {
        let n = sanitize_file_name("AC/DC", "Back: in? Black!", "http://x/y.mp3?token=abc");
        assert_eq!(n, "AC_DC - Back_ in_ Black_.mp3");
    }

    #[test]
    fn safe_join_rejects_traversal() {
        let root = Path::new("/data/Téléchargements");
        assert!(safe_join(root, "a.mp3").is_some());
        assert!(safe_join(root, ".abc.part").is_some());
        assert!(safe_join(root, "../evil").is_none());
        assert!(safe_join(root, "..").is_none());
        assert!(safe_join(root, "sub/dir.mp3").is_none());
        assert!(safe_join(root, &format!("sub{}dir.mp3", char::from(92))).is_none());
        assert!(safe_join(root, "").is_none());
    }

    #[test]
    fn sanitize_empty_falls_back() {
        assert_eq!(sanitize_file_name("", "", "http://x/y"), "morceau");
        assert_eq!(
            sanitize_file_name("", "Titre", "http://x/y.flac"),
            "Titre.flac"
        );
    }

    #[test]
    fn progress_bounds() {
        let mut j = DownloadJob {
            id: "x".into(),
            uri: "u".into(),
            source_id: "s".into(),
            title: "t".into(),
            artist: "a".into(),
            album: "".into(),
            file_name: "f.mp3".into(),
            status: JobStatus::Active,
            total_bytes: Some(200),
            done_bytes: 100,
            error: None,
            created_at: 0,
            finished_at: None,
        };
        assert_eq!(j.progress(), Some(50.0));
        j.done_bytes = 999;
        assert_eq!(j.progress(), Some(100.0));
        j.total_bytes = None;
        assert_eq!(j.progress(), None);
    }

    #[test]
    fn hub_enqueue_dedup_and_actions() {
        let dir = std::env::temp_dir().join(format!("auris-dl-test-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&dir).unwrap();
        let hub = DownloadsHub::new(&dir);
        let mk = |uri: &str| DownloadJob {
            id: uuid::Uuid::new_v4().to_string(),
            uri: uri.into(),
            source_id: "archive".into(),
            title: "T".into(),
            artist: "A".into(),
            album: "".into(),
            file_name: "A - T.mp3".into(),
            status: JobStatus::Queued,
            total_bytes: None,
            done_bytes: 0,
            error: None,
            created_at: 0,
            finished_at: None,
        };
        hub.enqueue(mk("http://x/1.mp3")).unwrap();
        // doublon même uri → erreur
        assert!(hub.enqueue(mk("http://x/1.mp3")).is_err());
        // uri différent → ok
        let j2 = hub.enqueue(mk("http://x/2.mp3")).unwrap();
        assert_eq!(hub.list().len(), 2);
        // pause d'un job queued
        hub.pause(&j2.id).unwrap();
        assert_eq!(hub.find(&j2.id).unwrap().status, JobStatus::Paused);
        // resume
        hub.resume(&j2.id).unwrap();
        assert_eq!(hub.find(&j2.id).unwrap().status, JobStatus::Queued);
        // cancel d'un job queued
        hub.cancel(&j2.id).unwrap();
        assert_eq!(hub.find(&j2.id).unwrap().status, JobStatus::Cancelled);
        // retry d'un job annulé
        hub.retry(&j2.id).unwrap();
        assert_eq!(hub.find(&j2.id).unwrap().status, JobStatus::Queued);
        // remove
        hub.remove(&j2.id).unwrap();
        assert_eq!(hub.list().len(), 1);
        // persistance : un nouveau hub relit le fichier
        let hub2 = DownloadsHub::new(&dir);
        assert_eq!(hub2.list().len(), 1);
        // reset active -> queued
        hub2.update(&hub2.list()[0].id, |j| j.status = JobStatus::Active);
        hub2.reset_active_to_queued();
        assert_eq!(hub2.list()[0].status, JobStatus::Queued);
        let _ = std::fs::remove_dir_all(&dir);
    }
}
