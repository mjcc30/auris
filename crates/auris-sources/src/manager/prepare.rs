//! Preparation of the next track (#832): what `open_uri` would resolve
//! (Spotify copy, YouTube link) is resolved while the current track plays.

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

use auris_core::{AurisError, Result, SourceKind};

use super::SourcesManager;
use crate::{UriRef, resolve_uri};

tokio::task_local! {
    /// Cancel flag of the preparation this task runs (#869). Playback and
    /// browsing share the same searches and never set it.
    pub(crate) static CANCELLED: Arc<AtomicBool>;
}

/// The cancel flag of this task, for work moved to another thread.
pub(crate) fn cancel_flag() -> Arc<AtomicBool> {
    CANCELLED.try_with(Arc::clone).unwrap_or_default()
}

/// Called before each costly step: an error once the preparation is cancelled.
pub(crate) fn check_wanted(cancelled: &AtomicBool) -> Result<()> {
    if cancelled.load(Ordering::SeqCst) {
        return Err(AurisError::other("préparation annulée"));
    }
    Ok(())
}

/// Held by a future whose work runs on another thread: once the future is
/// dropped (track stopped, client gone), the flag tells that work so (#1014).
#[derive(Default)]
pub(crate) struct WantedWhileHeld(pub(crate) Arc<AtomicBool>);

impl Drop for WantedWhileHeld {
    fn drop(&mut self) {
        self.0.store(true, Ordering::SeqCst);
    }
}

impl SourcesManager {
    /// Resolves ahead what opening `uri` needs, without opening it: the
    /// copy of a Spotify track, the link of a YouTube video. Opening it
    /// later finds them in the caches, with no extraction. Once `cancelled`
    /// is set, no new search or extraction starts (#869); the running one
    /// ends and its result is kept, the track may be opened next.
    pub async fn prepare_uri(&self, uri: &str, cancelled: Arc<AtomicBool>) -> Result<()> {
        CANCELLED.scope(cancelled, self.prepare_steps(uri)).await
    }

    async fn prepare_steps(&self, uri: &str) -> Result<()> {
        let target = if uri.starts_with("spotify:") {
            self.spotify_target(uri).await?
        } else if let Some(Ok(copy)) = self.deezer_target(uri).await {
            copy
        } else {
            uri.to_string()
        };
        match resolve_uri(&target)? {
            UriRef::Src { source_id, path } => {
                check_wanted(&cancel_flag())?;
                self.require_backend(&source_id)?.prepare(&path).await
            }
            UriRef::Http(_) => Ok(()),
        }
    }

    /// Playable copy of a Spotify track, one search at a time: the
    /// preparation of the next track and its playback never run two
    /// searches (two yt-dlp calls) for the same track.
    pub(crate) async fn spotify_target(&self, uri: &str) -> Result<String> {
        let _one_at_a_time = self.spotify_resolving.lock().await;
        crate::spotify_match::playable_uri(self, uri).await
    }

    /// Deezer id of a track of a Deezer source; `None` for any other URI.
    pub(super) fn deezer_track_id(&self, uri: &str) -> Option<String> {
        let Ok(UriRef::Src { source_id, path }) = resolve_uri(uri) else {
            return None;
        };
        let id = crate::deezer_match::track_id(&path)?;
        matches!(self.get(&source_id)?.kind, SourceKind::Deezer).then(|| id.to_string())
    }

    /// Full-length copy of a Deezer track (#666), one search at a time like
    /// a Spotify track; `None` for any other URI.
    pub(super) async fn deezer_target(&self, uri: &str) -> Option<Result<String>> {
        let id = self.deezer_track_id(uri)?;
        let _one_at_a_time = self.spotify_resolving.lock().await;
        Some(crate::deezer_match::full_copy(self, uri, &id).await)
    }
}

#[cfg(test)]
mod tests {
    use std::sync::Mutex;
    use std::time::Duration;

    use async_trait::async_trait;
    use auris_core::{BrowseEntry, Source};

    use super::*;
    use crate::spotify_link::SpotifyTrack;
    use crate::spotify_match::found_copy;
    use crate::{SeekRead, SourceBackend};

    /// Backend that records what it was asked to prepare or search.
    struct Recorder {
        source: Source,
        prepared: Arc<Mutex<Vec<String>>>,
    }

    #[async_trait]
    impl SourceBackend for Recorder {
        fn source(&self) -> &Source {
            &self.source
        }
        async fn list(&self, _rel_path: &str) -> Result<Vec<BrowseEntry>> {
            Ok(vec![])
        }
        async fn open(&self, _rel_path: &str) -> Result<Box<dyn SeekRead>> {
            Err(auris_core::AurisError::other("not in this test"))
        }
        async fn prepare(&self, rel_path: &str) -> Result<()> {
            self.prepared.lock().unwrap().push(rel_path.to_string());
            Ok(())
        }
        async fn search(&self, query: &str) -> Result<Vec<BrowseEntry>> {
            self.prepared
                .lock()
                .unwrap()
                .push(format!("search {query}"));
            Ok(vec![])
        }
    }

    fn manager_with_recorder() -> (SourcesManager, Arc<Mutex<Vec<String>>>) {
        let mgr = SourcesManager::new(vec![]).unwrap();
        let prepared = Arc::new(Mutex::new(Vec::new()));
        let source = Source {
            id: "rec".into(),
            name: "rec".into(),
            kind: SourceKind::Http { base_url: None },
            enabled: true,
        };
        mgr.backends.write().unwrap().insert(
            "rec".into(),
            Arc::new(Recorder {
                source,
                prepared: prepared.clone(),
            }),
        );
        (mgr, prepared)
    }

    #[tokio::test]
    async fn a_spotify_track_prepares_its_copy_832() {
        let (mgr, prepared) = manager_with_recorder();
        // track_key normalizes through parse_link: the id must be 22 base62 chars.
        let key = "spotify:track:0123456789abcdefghijkl";
        mgr.spotify_cache
            .lock()
            .unwrap()
            .insert(key.into(), "src://rec/video/abc".into());
        mgr.prepare_uri(key, Arc::default()).await.unwrap();
        assert_eq!(*prepared.lock().unwrap(), ["video/abc"]);
    }

    #[tokio::test]
    async fn a_source_track_is_prepared_by_its_backend_832() {
        let (mgr, prepared) = manager_with_recorder();
        mgr.prepare_uri("src://rec/video/def", Arc::default())
            .await
            .unwrap();
        assert_eq!(*prepared.lock().unwrap(), ["video/def"]);
    }

    #[tokio::test]
    async fn a_deezer_track_prepares_its_full_copy_666() {
        let (mgr, prepared) = manager_with_recorder();
        mgr.sources.write().unwrap().push(Source {
            id: "dz".into(),
            name: "Deezer".into(),
            kind: SourceKind::Deezer,
            enabled: true,
        });
        mgr.spotify_cache
            .lock()
            .unwrap()
            .insert("src://dz/track/1".into(), "src://rec/video/abc".into());
        mgr.prepare_uri("src://dz/track/1", Arc::default())
            .await
            .unwrap();
        assert_eq!(*prepared.lock().unwrap(), ["video/abc"]);
    }

    #[tokio::test]
    async fn nothing_to_prepare_for_a_plain_url_832() {
        let (mgr, prepared) = manager_with_recorder();
        mgr.prepare_uri("https://example.org/a.flac", Arc::default())
            .await
            .unwrap();
        assert!(prepared.lock().unwrap().is_empty());
        assert!(
            mgr.prepare_uri("src://missing/a.flac", Arc::default())
                .await
                .is_err()
        );
    }

    fn cancelled(value: bool) -> Arc<AtomicBool> {
        Arc::new(AtomicBool::new(value))
    }

    fn wanted_track() -> SpotifyTrack {
        SpotifyTrack {
            title: "Title".into(),
            artists: vec!["Artist".into()],
            album: None,
            duration_ms: 0,
            uri: "src://dz/track/1".into(),
            year: None,
            audio_preview_url: None,
            cover_url: None,
        }
    }

    #[tokio::test]
    async fn cancelled_behind_another_search_prepares_nothing_869() {
        let (mgr, prepared) = manager_with_recorder();
        let key = "spotify:track:0123456789abcdefghijkl";
        // the copy is known: a missing check shows without any network call
        mgr.spotify_cache
            .lock()
            .unwrap()
            .insert(key.into(), "src://rec/video/abc".into());
        let flag = cancelled(false);
        let running_search = mgr.spotify_resolving.lock().await;
        let (result, ()) = tokio::join!(mgr.prepare_uri(key, flag.clone()), async {
            flag.store(true, Ordering::SeqCst);
            drop(running_search);
        });
        assert!(result.is_err());
        assert!(prepared.lock().unwrap().is_empty());
        assert!(mgr.spotify_resolving.try_lock().is_ok(), "lock released");
    }

    #[tokio::test]
    async fn cancelled_before_its_search_reads_nothing_869() {
        let (mgr, _) = manager_with_recorder();
        let unread = async { panic!("the track is read although cancelled") };
        let copy = found_copy(&mgr, "src://dz/track/1", unread);
        assert!(CANCELLED.scope(cancelled(true), copy).await.is_err());
    }

    #[tokio::test]
    async fn cancelled_while_the_track_is_read_searches_no_source_869() {
        let (mgr, prepared) = manager_with_recorder();
        mgr.sources.write().unwrap().push(Source {
            id: "rec".into(),
            name: "rec".into(),
            kind: serde_json::from_str(r#"{"kind":"qobuz","user":"","password":""}"#).unwrap(),
            enabled: true,
        });
        let flag = cancelled(false);
        let read = async {
            flag.store(true, Ordering::SeqCst);
            Ok(wanted_track())
        };
        let copy = found_copy(&mgr, "src://dz/track/1", read);
        assert!(CANCELLED.scope(flag.clone(), copy).await.is_err());
        assert!(prepared.lock().unwrap().is_empty());

        // playback has no flag: the same search runs
        let copy = found_copy(&mgr, "src://dz/track/1", async { Ok(wanted_track()) });
        assert!(copy.await.is_err(), "the recorder finds nothing");
        assert_eq!(*prepared.lock().unwrap(), ["search Artist title"]);
    }

    /// A YouTube source whose yt-dlp takes a second and notes when it starts
    /// and ends. It gives a link that leads nowhere, and two search results.
    /// `AURIS_YTDLP` is held for the whole test.
    struct SlowSearch {
        mgr: SourcesManager,
        id: String,
        runtime: tokio::runtime::Runtime,
        dir: std::path::PathBuf,
        _env: crate::test_env::TestEnv,
    }

    impl SlowSearch {
        fn start() -> Self {
            let dir = std::env::temp_dir().join(format!("auris-search-{}", uuid::Uuid::new_v4()));
            std::fs::create_dir_all(&dir).unwrap();
            let (tool, runs) = (dir.join("yt-dlp.cmd"), dir.join("runs"));
            let runs = runs.display();
            let body = if cfg!(windows) {
                format!(
                    "@echo off\r\necho start>> \"{runs}\"\r\nping -n 2 127.0.0.1 > nul\r\n\
                     echo end>> \"{runs}\"\r\necho 140^|m4a^|http://\r\n\
                     echo a^|Artist - First\r\necho b^|Artist - Second\r\n"
                )
            } else {
                format!(
                    "#!/bin/sh\necho start >> \"{runs}\"\nsleep 1\necho end >> \"{runs}\"\n\
                     echo '140|m4a|http://'\n\
                     echo 'a|Artist - First'\necho 'b|Artist - Second'\n"
                )
            };
            crate::test_script::write_script(&tool, &body);
            let mut env = crate::test_env::TestEnv::lock();
            env.set("AURIS_YTDLP", &tool);
            // its own id: what is kept of a search given up outlives a test
            let id = uuid::Uuid::new_v4().to_string();
            let youtube = serde_json::from_str(r#"{"kind":"youtube"}"#).unwrap();
            SlowSearch {
                mgr: SourcesManager::new(vec![Source {
                    id: id.clone(),
                    name: "YouTube".into(),
                    kind: youtube,
                    enabled: true,
                }])
                .unwrap(),
                id,
                runtime: tokio::runtime::Builder::new_current_thread()
                    .enable_all()
                    .build()
                    .unwrap(),
                dir,
                _env: env,
            }
        }

        fn video(&self, id: &str) -> String {
            format!("src://{}/video/{id}", self.id)
        }

        fn runs(&self) -> String {
            let runs = std::fs::read_to_string(self.dir.join("runs")).unwrap_or_default();
            runs.split_whitespace().collect::<Vec<_>>().join(" ")
        }

        /// What `open_uri` does for a Spotify or Deezer track, once read.
        async fn copy_of(&self, title: &str) -> Result<String> {
            let _one_at_a_time = self.mgr.spotify_resolving.lock().await;
            let want = SpotifyTrack {
                title: title.into(),
                ..wanted_track()
            };
            found_copy(&self.mgr, title, async { Ok(want) }).await
        }

        /// Drops `opening` once yt-dlp runs, as a Next does.
        fn give_up_running<T>(&self, opening: impl Future<Output = T>) {
            let started = async {
                while self.runs().is_empty() {
                    tokio::time::sleep(Duration::from_millis(5)).await;
                }
            };
            self.runtime.block_on(async {
                tokio::select! {
                    _ = opening => panic!("over before it was given up"),
                    _ = started => {}
                }
            });
        }
    }

    impl Drop for SlowSearch {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.dir);
        }
    }

    #[test]
    fn a_search_given_up_ends_before_the_next_one_starts_1014() {
        let slow = SlowSearch::start();
        slow.give_up_running(slow.copy_of("First"));
        let copy = slow.runtime.block_on(slow.copy_of("Second"));
        assert_eq!(slow.runs(), "start end start end");
        assert_eq!(copy.unwrap(), slow.video("b"));
    }

    /// Next while the preload of the next track is still searching it.
    #[test]
    fn a_search_given_up_answers_for_the_same_track_1014() {
        let slow = SlowSearch::start();
        slow.give_up_running(slow.copy_of("First"));
        // given up while it waits: it never starts
        let waiting = slow.copy_of("Second");
        let waited = slow
            .runtime
            .block_on(async { tokio::time::timeout(Duration::from_millis(100), waiting).await });
        assert!(waited.is_err());
        let copy = slow.runtime.block_on(slow.copy_of("First"));
        assert_eq!(slow.runs(), "start end");
        assert_eq!(copy.unwrap(), slow.video("a"));
    }

    /// Opened twice at once (its preload, then Next): the second one waits for
    /// the link of the first one (#832), without the lock of the searches.
    #[test]
    fn a_spotify_track_opened_twice_reads_its_link_once_1170() {
        let slow = SlowSearch::start();
        let key = "spotify:track:0123456789abcdefghijkl";
        let copy = slow.video("dQw4w9WgXcQ");
        let mut known = slow.mgr.spotify_cache.lock().unwrap();
        known.insert(key.into(), copy);
        drop(known);
        let (first, second) = slow
            .runtime
            .block_on(async { tokio::join!(slow.mgr.open_uri(key), slow.mgr.open_uri(key)) });
        // the link leads nowhere: it was read, then refused
        assert!(first.is_err() && second.is_err());
        assert_eq!(slow.runs(), "start end");
    }

    #[test]
    fn a_link_given_up_is_read_before_the_next_search_starts_1014() {
        let slow = SlowSearch::start();
        slow.give_up_running(slow.mgr.open_uri(&slow.video("dQw4w9WgXcQ")));
        let copy = slow.runtime.block_on(slow.copy_of("Second"));
        assert_eq!(slow.runs(), "start end start end");
        assert_eq!(copy.unwrap(), slow.video("b"));
    }
}
