//! Opening a URI for playback: the Spotify copy, a source file (archive.org
//! through the stream cache) or a plain HTTP URL (a webradio when endless).

use std::sync::Arc;

use auris_core::{MutexExt, Result, SourceKind};

use super::SourcesManager;
use crate::stream_cache::DirectOpener;
use crate::{SeekRead, UriRef, resolve_uri};

/// Runs a future to completion on the current thread, outside any runtime:
/// the stream-cache direct reader is opened from the synchronous decoder.
pub(crate) fn block_on<F: std::future::Future>(future: F) -> F::Output {
    struct Unpark(std::thread::Thread);
    impl std::task::Wake for Unpark {
        fn wake(self: Arc<Self>) {
            self.0.unpark();
        }
    }
    let waker = Arc::new(Unpark(std::thread::current())).into();
    let mut cx = std::task::Context::from_waker(&waker);
    let mut future = std::pin::pin!(future);
    loop {
        if let std::task::Poll::Ready(output) = future.as_mut().poll(&mut cx) {
            return output;
        }
        std::thread::park();
    }
}

impl SourcesManager {
    /// Opens a URI for seekable playback.
    pub async fn open_uri(&self, uri: &str) -> Result<Box<dyn SeekRead>> {
        self.open_uri_with_priority(uri, false).await
    }

    /// Opens a URI for the lower-priority next-track preloader.
    pub async fn open_uri_prefetch(&self, uri: &str) -> Result<Box<dyn SeekRead>> {
        self.open_uri_with_priority(uri, true).await
    }

    pub(crate) async fn open_uri_with_priority(
        &self,
        uri: &str,
        prefetch: bool,
    ) -> Result<Box<dyn SeekRead>> {
        if uri.starts_with("spotify:") {
            return Box::pin(crate::spotify_match::open(self, uri, prefetch)).await;
        }
        // #666: a Deezer track plays its full-length copy, else its preview
        match self.deezer_target(uri).await {
            Some(Ok(copy)) => match Box::pin(self.open_uri_with_priority(&copy, prefetch)).await {
                Ok(reader) => return Ok(reader),
                Err(e) => {
                    // the copy is gone (video deleted): look again next time
                    self.spotify_cache.lock_or_recover().remove(uri);
                    let copy = auris_core::public_link(&copy);
                    tracing::warn!("deezer: copie {copy} illisible ({e}), extrait 30 s joué");
                }
            },
            Some(Err(e)) => {
                tracing::info!("deezer: pas de copie complète ({e}), extrait 30 s joué")
            }
            None => {}
        }
        match resolve_uri(uri)? {
            UriRef::Src { source_id, path } => {
                let b = self.require_backend(&source_id)?;
                let is_archive = matches!(
                    self.get(&source_id).map(|source| source.kind),
                    Some(SourceKind::Archive)
                );
                if is_archive && let Some(reader) = self.stream_cache.open_existing(uri)? {
                    return Ok(reader);
                }
                let reader = b.open(&path).await?;
                if is_archive {
                    // Far seeks read straight from Archive.org instead of waiting
                    // for the sequential download; opened only when needed.
                    let direct: DirectOpener = Box::new(move || block_on(b.open(&path)));
                    self.stream_cache
                        .open_with_direct(uri, reader, Some(direct), prefetch)
                } else {
                    Ok(reader)
                }
            }
            UriRef::Http(url) => {
                let f = self.http.open_url(&url)?;
                if f.size() == 0 {
                    // no Content-Length: live stream (webradio), not a
                    // file — switch to the endless stream reader
                    // (in a dedicated thread: the blocking reqwest client does
                    // not support being created/destroyed in this async context)
                    drop(f);
                    Ok(Box::new(crate::live::open_live_offthread(&url)?))
                } else {
                    Ok(Box::new(f))
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use std::io::Read;
    use std::sync::Mutex;

    use async_trait::async_trait;
    use auris_core::{AurisError, BrowseEntry, Source};

    use super::*;
    use crate::SourceBackend;

    /// Backend that serves `body` (or fails) and records what was opened.
    struct Fake {
        source: Source,
        body: Option<&'static [u8]>,
        opened: Arc<Mutex<Vec<String>>>,
    }

    #[async_trait]
    impl SourceBackend for Fake {
        fn source(&self) -> &Source {
            &self.source
        }
        async fn list(&self, _rel_path: &str) -> Result<Vec<BrowseEntry>> {
            Ok(vec![])
        }
        async fn open(&self, rel_path: &str) -> Result<Box<dyn SeekRead>> {
            self.opened.lock().unwrap().push(rel_path.to_string());
            let body = self.body.ok_or_else(|| AurisError::other("video gone"))?;
            Ok(Box::new(std::io::Cursor::new(body.to_vec())))
        }
    }

    fn source(id: &str, kind: SourceKind) -> Source {
        Source {
            id: id.into(),
            name: id.into(),
            kind,
            enabled: true,
        }
    }

    /// A Deezer source whose track 1 has a known copy on "yt"; the copy
    /// plays when `copy_plays`. No network: both backends are fakes.
    fn manager(copy_plays: bool) -> (SourcesManager, Arc<Mutex<Vec<String>>>) {
        let dz = source("dz", SourceKind::Deezer);
        let m = SourcesManager::new(vec![dz.clone()]).unwrap();
        let opened = Arc::new(Mutex::new(Vec::new()));
        let fake = |source, body| {
            Arc::new(Fake {
                source,
                body,
                opened: opened.clone(),
            }) as Arc<dyn SourceBackend>
        };
        let yt = source("yt", SourceKind::Http { base_url: None });
        let mut backends = m.backends.write().unwrap();
        backends.insert("dz".into(), fake(dz, Some(b"preview".as_slice())));
        backends.insert(
            "yt".into(),
            fake(yt, copy_plays.then_some(b"full".as_slice())),
        );
        drop(backends);
        m.spotify_cache
            .lock()
            .unwrap()
            .insert("src://dz/track/1".into(), "src://yt/video/a".into());
        (m, opened)
    }

    async fn read_all(m: &SourcesManager, uri: &str) -> String {
        let mut s = String::new();
        m.open_uri(uri)
            .await
            .unwrap()
            .read_to_string(&mut s)
            .unwrap();
        s
    }

    #[tokio::test]
    async fn a_deezer_track_plays_its_full_copy_666() {
        let (m, opened) = manager(true);
        assert_eq!(read_all(&m, "src://dz/track/1").await, "full");
        assert_eq!(*opened.lock().unwrap(), ["video/a"]);
    }

    #[tokio::test]
    async fn an_unreadable_copy_falls_back_to_the_preview_666() {
        let (m, opened) = manager(false);
        assert_eq!(read_all(&m, "src://dz/track/1").await, "preview");
        assert_eq!(*opened.lock().unwrap(), ["video/a", "track/1"]);
        // the copy is looked up again next time
        assert!(m.spotify_cache.lock().unwrap().is_empty());
    }

    #[tokio::test]
    async fn an_unreadable_copy_is_logged_without_its_private_parts_1039() {
        let (m, _) = manager(false);
        let copy = "src://yt/http://bob:PASSMARK@h/a.flac?sig=SECRETMARK";
        m.spotify_cache
            .lock()
            .unwrap()
            .insert("src://dz/track/1".into(), copy.into());
        let log = crate::test_log::TestLog::start();
        assert_eq!(read_all(&m, "src://dz/track/1").await, "preview");
        let log = log.text();
        assert!(
            log.contains("copie src://yt/http://h/a.flac illisible"),
            "{log}"
        );
        assert!(!log.contains("MARK"), "{log}");
    }

    /// The copy the user chose for a Spotify track may be a Deezer track, which
    /// has a copy of its own.
    #[tokio::test]
    async fn a_spotify_track_whose_copy_is_on_deezer_plays_1170() {
        let (m, opened) = manager(true);
        let track = "spotify:track:0123456789abcdefghijkl";
        m.spotify_cache
            .lock()
            .unwrap()
            .insert(track.into(), "src://dz/track/1".into());
        let played = tokio::time::timeout(std::time::Duration::from_secs(5), read_all(&m, track));
        assert_eq!(played.await.expect("it waits for itself"), "full");
        assert_eq!(*opened.lock().unwrap(), ["video/a"]);
    }

    #[tokio::test]
    async fn only_deezer_tracks_are_matched_666() {
        let (m, opened) = manager(true);
        // a `track/<id>` path of another kind of source opens as is
        assert_eq!(read_all(&m, "src://yt/track/1").await, "full");
        assert_eq!(*opened.lock().unwrap(), ["track/1"]);
    }
}
