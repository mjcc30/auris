//! Job queue: state, persistence and pause/cancel signals.

use std::collections::HashSet;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};

use auris_core::{AurisError, MutexExt};
use tokio::sync::Notify;

use super::{DownloadJob, JobStatus, Persisted};
use auris_core::json_store;

/// Download hub: shared state + persistence + pause/cancel signals.
pub struct DownloadsHub {
    pub(super) state: Arc<Mutex<Persisted>>,
    pub(super) notify: Arc<Notify>,
    /// None when the file could not be read: it is then never written.
    persist_path: Option<PathBuf>,
    pub(super) pause: Arc<Mutex<HashSet<String>>>,
    pub(super) cancel: Arc<Mutex<HashSet<String>>>,
}

impl DownloadsHub {
    pub fn new(data_dir: &Path) -> Self {
        let path = data_dir.join("downloads.json");
        let (state, persist_path) = match json_store::load::<Persisted>(&path) {
            Ok(state) => (state, Some(path)),
            Err(_) => (Persisted::default(), None),
        };
        DownloadsHub {
            state: Arc::new(Mutex::new(state)),
            notify: Arc::new(Notify::new()),
            persist_path,
            pause: Arc::new(Mutex::new(HashSet::new())),
            cancel: Arc::new(Mutex::new(HashSet::new())),
        }
    }

    pub(super) fn save(&self) {
        let Some(path) = &self.persist_path else {
            return;
        };
        let s = self.state.lock_or_recover();
        if let Err(e) = json_store::save(path, &*s) {
            tracing::error!("téléchargements: file non enregistrée: {e}");
        }
    }

    pub fn list(&self) -> Vec<DownloadJob> {
        self.state.lock_or_recover().jobs.clone()
    }

    /// Moves `active` jobs (crash/restart) to `queued` for resumption.
    pub fn reset_active_to_queued(&self) {
        let mut s = self.state.lock_or_recover();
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
            .lock_or_recover()
            .jobs
            .iter()
            .find(|j| j.id == id)
            .cloned()
    }

    pub(super) fn update<F: FnOnce(&mut DownloadJob)>(&self, id: &str, f: F) {
        let mut s = self.state.lock_or_recover();
        if let Some(j) = s.jobs.iter_mut().find(|j| j.id == id) {
            f(j);
        }
        drop(s);
        self.save();
    }

    /// Adds a job. Error if an active/queued/done job already exists for this uri.
    pub fn enqueue(&self, job: DownloadJob) -> Result<DownloadJob, AurisError> {
        let mut s = self.state.lock_or_recover();
        if s.jobs.iter().any(|j| {
            j.uri == job.uri
                && matches!(
                    j.status,
                    JobStatus::Queued | JobStatus::Active | JobStatus::Paused | JobStatus::Done
                )
        }) {
            return Err(AurisError::other(format!(
                "ce morceau est déjà en file de téléchargement ou téléchargé ({})",
                auris_core::public_link(&job.uri)
            )));
        }
        s.jobs.push(job.clone());
        drop(s);
        self.save();
        self.notify.notify_one();
        Ok(job)
    }

    pub(super) fn next_queued(&self) -> Option<DownloadJob> {
        self.state
            .lock_or_recover()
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
        self.pause.lock_or_recover().insert(id.to_string());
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
        self.pause.lock_or_recover().remove(id);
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
        self.cancel.lock_or_recover().remove(id);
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
        self.cancel.lock_or_recover().insert(id.to_string());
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
        let mut s = self.state.lock_or_recover();
        let before = s.jobs.len();
        s.jobs.retain(|j| j.id != id);
        if s.jobs.len() == before {
            return Err(AurisError::other("job introuvable"));
        }
        drop(s);
        self.save();
        self.cancel.lock_or_recover().remove(id);
        self.pause.lock_or_recover().remove(id);
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn mk(uri: &str) -> DownloadJob {
        DownloadJob {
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
        }
    }

    #[test]
    fn a_panic_during_a_download_does_not_block_the_list_614() {
        let dir = std::env::temp_dir().join(format!("auris-dl-test-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&dir).unwrap();
        let hub = Arc::new(DownloadsHub::new(&dir));
        let job = hub.enqueue(mk("http://x/1.mp3")).unwrap();

        let (worker, id) = (hub.clone(), job.id.clone());
        let bug = std::thread::spawn(move || worker.update(&id, |_| panic!("simulated bug")));
        assert!(bug.join().is_err());
        assert!(hub.state.is_poisoned());

        assert_eq!(hub.list().len(), 1);
        hub.pause(&job.id).unwrap();
        hub.enqueue(mk("http://x/2.mp3")).unwrap();
        // the file holds the whole list
        let reread = DownloadsHub::new(&dir).list();
        let statuses: Vec<_> = reread.iter().map(|j| j.status).collect();
        assert_eq!(statuses, [JobStatus::Paused, JobStatus::Queued]);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn hub_enqueue_dedup_and_actions() {
        let dir = std::env::temp_dir().join(format!("auris-dl-test-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&dir).unwrap();
        let hub = DownloadsHub::new(&dir);
        hub.enqueue(mk("http://x/1.mp3")).unwrap();
        // duplicate same uri -> error
        assert!(hub.enqueue(mk("http://x/1.mp3")).is_err());
        // the refusal names the link without its private parts (#1039)
        let link = "http://bob:PASSMARK@x/3.mp3?sig=SECRETMARK";
        let j3 = hub.enqueue(mk(link)).unwrap();
        let refused = hub.enqueue(mk(link)).unwrap_err().to_string();
        assert!(refused.contains("(http://x/3.mp3)"), "{refused}");
        hub.remove(&j3.id).unwrap();
        // different uri -> ok
        let j2 = hub.enqueue(mk("http://x/2.mp3")).unwrap();
        assert_eq!(hub.list().len(), 2);
        // pause a queued job
        hub.pause(&j2.id).unwrap();
        assert_eq!(hub.find(&j2.id).unwrap().status, JobStatus::Paused);
        // resume
        hub.resume(&j2.id).unwrap();
        assert_eq!(hub.find(&j2.id).unwrap().status, JobStatus::Queued);
        // cancel a queued job
        hub.cancel(&j2.id).unwrap();
        assert_eq!(hub.find(&j2.id).unwrap().status, JobStatus::Cancelled);
        // retry a cancelled job
        hub.retry(&j2.id).unwrap();
        assert_eq!(hub.find(&j2.id).unwrap().status, JobStatus::Queued);
        // remove
        hub.remove(&j2.id).unwrap();
        assert_eq!(hub.list().len(), 1);
        // persistence: a new hub re-reads the file
        let hub2 = DownloadsHub::new(&dir);
        assert_eq!(hub2.list().len(), 1);
        // reset active -> queued
        hub2.update(&hub2.list()[0].id, |j| j.status = JobStatus::Active);
        hub2.reset_active_to_queued();
        assert_eq!(hub2.list()[0].status, JobStatus::Queued);
        let _ = std::fs::remove_dir_all(&dir);
    }
}
