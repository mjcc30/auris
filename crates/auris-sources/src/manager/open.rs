//! Opening a URI for playback: the Spotify copy, a source file (archive.org
//! through the stream cache) or a plain HTTP URL (a webradio when endless).

use std::sync::Arc;

use auris_core::{AurisError, Result, SourceKind};

use super::SourcesManager;
use crate::stream_cache::DirectOpener;
use crate::{SeekRead, UriRef, resolve_uri};

/// Runs a future to completion on the current thread, outside any runtime:
/// the stream-cache direct reader is opened from the synchronous decoder.
pub(super) fn block_on<F: std::future::Future>(future: F) -> F::Output {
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
            // One search at a time (#832): the preparation of the next track
            // and its playback never run two yt-dlp extractions together.
            let _one_at_a_time = self.spotify_resolving.lock().await;
            return Box::pin(crate::spotify_match::open(self, uri, prefetch)).await;
        }
        match resolve_uri(uri)? {
            UriRef::Src { source_id, path } => {
                let b = self
                    .backend(&source_id)
                    .ok_or_else(|| AurisError::SourceNotFound(source_id.clone()))?;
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
