//! Webradio source: an HTTP(S) stream is played directly (no browsing).

use async_trait::async_trait;
use auris_core::{AurisError, BrowseEntry, Result, Source, SourceKind};

use crate::{SeekRead, SourceBackend};

pub struct RadioSource {
    source: Source,
    url: String,
}

impl RadioSource {
    pub fn new(source: Source) -> Result<Self> {
        let url = match &source.kind {
            SourceKind::Radio { url } => url.clone(),
            _ => return Err(AurisError::other("source non radio")),
        };
        if !(url.starts_with("http://") || url.starts_with("https://")) {
            return Err(AurisError::InvalidUri(auris_core::public_link(&url)));
        }
        Ok(RadioSource { source, url })
    }
}

#[async_trait]
impl SourceBackend for RadioSource {
    fn source(&self) -> &Source {
        &self.source
    }

    async fn list(&self, _rel_path: &str) -> Result<Vec<BrowseEntry>> {
        // a webradio = a single playable entry (the URI is the stream URL,
        // handled by the engine via UriRef::Http)
        Ok(vec![BrowseEntry {
            name: self.source.name.clone(),
            uri: self.url.clone(),
            is_dir: false,
            size: None,
            format: None,
            is_audio: true,
            meta: None,
        }])
    }

    async fn open(&self, _rel_path: &str) -> Result<Box<dyn SeekRead>> {
        // live stream (ICY): endless playback via the stream URL (dedicated thread,
        // the blocking reqwest client does not support the async context here)
        Ok(Box::new(crate::live::open_live_offthread(&self.url)?))
    }
}
