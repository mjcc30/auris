//! Sources that cannot be used yet: a disk unplugged, a NAS mounted later than
//! Auris (#1003) or switched off after the mount (#1011). They stay declared
//! and are tried again at each use.

use std::path::Path;
use std::sync::Arc;

use auris_core::{AurisError, Result, RwLockExt, Source, SourceKind};

use super::{SourcesManager, check_spotify_unique};
use crate::SourceBackend;
use crate::local::{LocalSource, require_dir};

impl SourcesManager {
    /// Adds a source of the configuration, kept even if it cannot be built. Its
    /// folder is only looked at aside, for the log: one that hangs would hold
    /// the start (#1011).
    pub(super) fn declare(&self, source: Source) {
        let built =
            check_spotify_unique(&self.list(), &source).and_then(|()| self.build_declared(&source));
        let name = format!("source {} ({})", source.id, source.name);
        match (built, folder_of(&source)) {
            (Err(e), _) => tracing::warn!("{name} unavailable: {e}"),
            (Ok(backend), folder) => {
                let mut backends = self.backends.write_or_recover();
                backends.insert(source.id.clone(), backend);
                if let Some(folder) = folder {
                    let folder = folder.to_path_buf();
                    std::thread::spawn(move || {
                        if let Err(e) = require_dir(&folder) {
                            tracing::warn!("{name} unavailable: {e}");
                        }
                    });
                }
            }
        }
        self.sources.write_or_recover().push(source);
    }

    /// Like `build_backend`, for a source already accepted once: its folder may
    /// be missing or hang, which each use then says.
    fn build_declared(&self, source: &Source) -> Result<Arc<dyn SourceBackend>> {
        match folder_of(source) {
            Some(folder) => Ok(Arc::new(LocalSource::unchecked(
                source.clone(),
                folder.to_path_buf(),
            ))),
            None => self.build_backend(source),
        }
    }

    pub fn backend(&self, id: &str) -> Option<Arc<dyn SourceBackend>> {
        self.require_backend(id).ok()
    }

    /// Backend of a source, or why there is none. An unavailable source is
    /// built here as soon as it can be, so it needs no timer and no restart.
    pub(crate) fn require_backend(&self, id: &str) -> Result<Arc<dyn SourceBackend>> {
        if let Some(backend) = self.backends.read_or_recover().get(id) {
            return Ok(backend.clone());
        }
        let source = self
            .get(id)
            .ok_or_else(|| AurisError::SourceNotFound(id.into()))?;
        check_spotify_unique(&self.list(), &source)?;
        let built = self.build_declared(&source)?;
        let mut backends = self.backends.write_or_recover();
        // removed or edited meanwhile: not kept
        if self.get(id).as_ref() != Some(&source) {
            return Ok(built);
        }
        Ok(backends.entry(source.id).or_insert(built).clone())
    }
}

/// Folder of the computer a source reads.
fn folder_of(source: &Source) -> Option<&Path> {
    match &source.kind {
        SourceKind::Local { path } | SourceKind::Usb { path } => Some(Path::new(path)),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use std::path::{Path, PathBuf};
    use std::sync::Arc;
    use std::time::{Duration, Instant};

    use auris_core::{Source, SourceKind};

    use super::super::SourcesManager;
    use crate::folder::Folder;
    use crate::test_hang::freeze;

    fn source(id: &str, kind: SourceKind) -> Source {
        Source {
            id: id.into(),
            name: id.into(),
            kind,
            enabled: true,
        }
    }

    fn folder(id: &str, path: &Path, usb: bool) -> Source {
        let path = path.to_str().unwrap().to_string();
        let kind = if usb {
            SourceKind::Usb { path }
        } else {
            SourceKind::Local { path }
        };
        source(id, kind)
    }

    /// `ok/a.wav` exists, `later` does not.
    fn music() -> (PathBuf, PathBuf, PathBuf) {
        let root = std::env::temp_dir().join(format!("auris-1003-{}", uuid::Uuid::new_v4()));
        let (ok, later) = (root.join("ok"), root.join("later"));
        std::fs::create_dir_all(&ok).unwrap();
        std::fs::write(ok.join("a.wav"), b"ok").unwrap();
        (root, ok, later)
    }

    #[tokio::test]
    async fn a_missing_folder_leaves_the_others_and_comes_back_1003() {
        for usb in [false, true] {
            let (root, ok, later) = music();
            let declared = vec![folder("gone", &later, usb), folder("ok", &ok, false)];
            let m = SourcesManager::new(declared.clone()).unwrap();

            // still declared, in its place: this list is what is saved
            assert_eq!(m.list(), declared);
            assert_eq!(m.browse("src://ok").await.unwrap().len(), 1);
            let why = m.browse("src://gone").await.unwrap_err().to_string();
            assert!(why.contains("dossier introuvable"), "{why}");
            let why = m.open_uri("src://gone/b.wav").await.err().unwrap();
            assert!(why.to_string().contains("dossier introuvable"), "{why}");
            let health = m.probe("gone").await;
            assert!(!health.ok && health.detail.contains("dossier introuvable"));

            std::fs::create_dir_all(&later).unwrap();
            std::fs::write(later.join("b.wav"), b"back").unwrap();
            assert!(m.open_uri("src://gone/b.wav").await.is_ok());
            assert!(m.probe("gone").await.ok);
            assert_eq!(m.list(), declared);
            let _ = std::fs::remove_dir_all(root);
        }
    }

    /// Runs `work` on another thread, so that a call that waits for the frozen
    /// folder fails the test instead of holding it.
    fn within<T: Send + 'static>(
        what: &str,
        work: impl FnOnce(tokio::runtime::Runtime) -> T + Send + 'static,
    ) -> T {
        let (tx, rx) = std::sync::mpsc::channel();
        std::thread::spawn(move || {
            // one worker: a call that waits on it stops the others
            let rt = tokio::runtime::Builder::new_current_thread()
                .enable_all()
                .build();
            tx.send(work(rt.unwrap()))
        });
        rx.recv_timeout(Duration::from_secs(10))
            .unwrap_or_else(|_| panic!("{what} waits for the hung folder"))
    }

    #[test]
    fn a_hung_folder_holds_neither_the_start_nor_the_others_1011() {
        for usb in [false, true] {
            let (root, ok, nas) = music();
            std::fs::create_dir_all(&nas).unwrap();
            std::fs::write(nas.join("b.wav"), b"back").unwrap();
            let declared = vec![folder("nas", &nas, usb), folder("ok", &ok, false)];
            // a short wait for this test, kept as long as the folder is used
            let _short = Folder::with_limit(&nas, Duration::from_millis(500));
            let frozen = freeze(&nas);

            let list = declared.clone();
            let m = within("the start", |_| {
                Arc::new(SourcesManager::new(list).unwrap())
            });
            assert_eq!(m.list(), declared);

            let hung = m.clone();
            within("a request", move |rt| {
                rt.block_on(async {
                    let (nas, ok) = tokio::join!(hung.browse("src://nas"), async {
                        let asked = Instant::now();
                        let files = hung.browse("src://ok").await.unwrap();
                        assert!(hung.open_uri("src://ok/a.wav").await.is_ok());
                        (files.len(), asked.elapsed())
                    });
                    let why = nas.unwrap_err().to_string();
                    assert!(why.contains("Folder not answering"), "{why}");
                    assert_eq!(ok.0, 1);
                    assert!(ok.1 < Duration::from_millis(400), "{:?}", ok.1);
                    let why = hung.open_uri("src://nas/b.wav").await.err().unwrap();
                    assert!(why.to_string().contains("Folder not answering"), "{why}");
                    let health = hung.probe("nas").await;
                    assert!(!health.ok && health.detail.contains("not answering"));
                });
            });

            drop(frozen);
            within("the return", move |rt| {
                rt.block_on(async {
                    while m.open_uri("src://nas/b.wav").await.is_err() {
                        tokio::time::sleep(Duration::from_millis(5)).await;
                    }
                    assert!(m.probe("nas").await.ok);
                });
            });
            let _ = std::fs::remove_dir_all(root);
        }
    }

    #[test]
    fn a_hung_folder_is_refused_by_hand_1011() {
        let (root, ok, nas) = music();
        std::fs::create_dir_all(&nas).unwrap();
        let _short = Folder::with_limit(&nas, Duration::from_millis(100));
        let _frozen = freeze(&nas);
        within("adding it", move |_| {
            let m = SourcesManager::new(vec![folder("ok", &ok, false)]).unwrap();
            let new = folder("nas", &nas, false);
            let why = m.add(new.clone()).unwrap_err().to_string();
            assert!(why.contains("Folder not answering"), "{why}");
            assert!(m.replace_all(vec![new]).is_err());
            assert_eq!(m.list(), [folder("ok", &ok, false)]);
        });
        let _ = std::fs::remove_dir_all(root);
    }

    #[test]
    fn a_wrong_folder_is_still_refused_by_hand_1003() {
        let (root, ok, later) = music();
        let m = SourcesManager::new(vec![folder("ok", &ok, false)]).unwrap();
        let why = m.add(folder("new", &later, false)).unwrap_err().to_string();
        assert!(why.contains("dossier introuvable"), "{why}");
        assert!(m.update(folder("ok", &later, false)).is_err());
        assert_eq!(m.list(), [folder("ok", &ok, false)]);
        let _ = std::fs::remove_dir_all(root);
    }

    #[test]
    fn a_source_with_invalid_fields_does_not_stop_the_start_1003() {
        let (root, ok, _) = music();
        let spotify = |id: &str| {
            source(
                id,
                SourceKind::Spotify {
                    device_name: String::new(),
                    username: "u".into(),
                    password: String::new(),
                    credentials_path: String::new(),
                    bitrate: 320,
                    backend: String::new(),
                    alsa_device: "default".into(),
                    cache_dir: String::new(),
                },
            )
        };
        let bad_url = SourceKind::Radio { url: "nope".into() };
        let no_url = SourceKind::Upnp { url: String::new() };
        let m = SourcesManager::new(vec![
            source("radio", bad_url),
            source("upnp", no_url),
            spotify("s1"),
            spotify("s2"),
            folder("ok", &ok, false),
        ])
        .unwrap();
        assert_eq!(m.list().len(), 5);
        let built: Vec<_> = m.list().into_iter().map(|s| s.id).collect();
        let built: Vec<_> = built.iter().filter(|id| m.backend(id).is_some()).collect();
        assert_eq!(built, ["s1", "ok"]);
        // the second Spotify source takes over once the first is gone (#737)
        m.remove("s1").unwrap();
        assert!(m.backend("s2").is_some());
        let _ = std::fs::remove_dir_all(root);
    }

    #[test]
    fn a_missing_source_can_be_disabled_moved_and_removed_1003() {
        let (root, ok, later) = music();
        let gone = folder("gone", &later, false);
        let m = SourcesManager::new(vec![gone.clone(), folder("ok", &ok, false)]).unwrap();
        // a reload of the same configuration does not refuse it
        assert!(m.replace_all(m.list()).unwrap().is_empty());
        m.move_source_to("gone", 1).unwrap();
        m.set_enabled("gone", false).unwrap();
        m.remove("gone").unwrap();
        std::fs::create_dir_all(&later).unwrap();
        assert!(
            m.backend("gone").is_none(),
            "a removed source stays removed"
        );
        let _ = std::fs::remove_dir_all(root);
    }
}
