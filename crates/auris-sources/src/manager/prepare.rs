//! Preparation of the next track (#832): what `open_uri` would resolve
//! (Spotify copy, YouTube link) is resolved while the current track plays.

use auris_core::{AurisError, Result};

use super::SourcesManager;
use crate::{UriRef, resolve_uri};

impl SourcesManager {
    /// Resolves ahead what opening `uri` needs, without opening it: the
    /// copy of a Spotify track, the link of a YouTube video. Opening it
    /// later finds them in the caches, with no extraction.
    pub async fn prepare_uri(&self, uri: &str) -> Result<()> {
        let target = if uri.starts_with("spotify:") {
            self.spotify_target(uri).await?
        } else {
            uri.to_string()
        };
        match resolve_uri(&target)? {
            UriRef::Src { source_id, path } => {
                let backend = self
                    .backend(&source_id)
                    .ok_or(AurisError::SourceNotFound(source_id))?;
                backend.prepare(&path).await
            }
            UriRef::Http(_) => Ok(()),
        }
    }

    /// Playable copy of a Spotify track, one search at a time: the
    /// preparation of the next track and its playback never run two
    /// searches (two yt-dlp calls) for the same track.
    pub(super) async fn spotify_target(&self, uri: &str) -> Result<String> {
        let _one_at_a_time = self.spotify_resolving.lock().await;
        crate::spotify_match::playable_uri(self, uri).await
    }
}

#[cfg(test)]
mod tests {
    use std::sync::{Arc, Mutex};

    use async_trait::async_trait;
    use auris_core::{BrowseEntry, Result, Source, SourceKind};

    use super::super::SourcesManager;
    use crate::{SeekRead, SourceBackend};

    /// Backend that records what it was asked to prepare.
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
        mgr.prepare_uri(key).await.unwrap();
        assert_eq!(*prepared.lock().unwrap(), ["video/abc"]);
    }

    #[tokio::test]
    async fn a_source_track_is_prepared_by_its_backend_832() {
        let (mgr, prepared) = manager_with_recorder();
        mgr.prepare_uri("src://rec/video/def").await.unwrap();
        assert_eq!(*prepared.lock().unwrap(), ["video/def"]);
    }

    #[tokio::test]
    async fn nothing_to_prepare_for_a_plain_url_832() {
        let (mgr, prepared) = manager_with_recorder();
        mgr.prepare_uri("https://example.org/a.flac").await.unwrap();
        assert!(prepared.lock().unwrap().is_empty());
        assert!(mgr.prepare_uri("src://missing/a.flac").await.is_err());
    }
}
