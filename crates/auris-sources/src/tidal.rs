//! Tidal source (#25) — v1 API (`api.tidal.com/v1`) + OAuth 2.0 redirect flow (#290).
//!
//! Authentication: the user signs in through the provider's own page
//! (authorize URL opened in a browser, e.g. Google sign-in like Volumio);
//! Auris only receives a loopback redirect, exchanges the code with PKCE
//! and stores the tokens locally (`<data-dir>/oauth/<id>.json`, 0600).
//! A legacy manually-entered bearer token is still accepted.
//! Playback goes through `GET /tracks/{id}/playbackinfopostpaywall` (param
//! `sessionId` = cookie `sid`) which returns a **base64 manifest**; when
//! `encryptionKey` is empty (stream not encrypted, e.g. LOSSLESS/
//! HI_RES_LOSSLESS served in clear), `urls[0]` is directly readable over
//! HTTP with Range — we hand it to the usual HTTP seekable reader. Tracks
//! are addressed as `src://<id>/track/<track_id>` and resolved at playback
//! time.

mod client;
mod entries;
mod json;
mod listing;
mod quality;

use async_trait::async_trait;
use auris_core::{AudioFormat, AurisError, BrowseEntry, Result, Source, SourceKind};

use crate::{SeekRead, SourceBackend, http::HttpSource};
use client::{RefreshCtx, TidalClient};
use listing::{list_sync, search_sync};

pub const DEFAULT_API_BASE: &str = "https://api.tidal.com/v1";

/// Tidal source: navigation + playback of tracks resolved on the fly.
pub struct TidalSource {
    source: Source,
    client: TidalClient,
    /// Seekable HTTP reader for Tidal streams (manifest URL).
    http: HttpSource,
}

impl TidalSource {
    pub fn new(source: Source) -> Result<Self> {
        Self::new_with_data_dir(source, None)
    }

    /// `data_dir` enables the OAuth session file (`<data_dir>/oauth/<id>.json`,
    /// #290) as a token source when the source has no manual token, and arms
    /// the refresh_token auto-renewal on 401.
    pub fn new_with_data_dir(source: Source, data_dir: Option<&std::path::Path>) -> Result<Self> {
        let (token, session_id, quality, api_base, client_id, token_url) = match &source.kind {
            SourceKind::Tidal {
                token,
                session_id,
                quality,
                api_base,
                client_id,
                token_url,
                ..
            } => (
                token.clone(),
                session_id.clone(),
                quality.clone(),
                api_base.clone(),
                client_id.clone(),
                token_url.clone(),
            ),
            _ => return Err(AurisError::other("source non tidal")),
        };
        // Token resolution order (#290): manual token in the config (legacy),
        // then the local OAuth session file. Empty token = degraded mode:
        // the source builds fine, API calls return a clear "not connected" error.
        let session = data_dir.and_then(|dir| {
            crate::oauth::session_path(dir, &source.id)
                .ok()
                .and_then(|p| crate::oauth::load_session(&p).ok())
        });
        let token = match token.filter(|t| !t.trim().is_empty()) {
            Some(t) => t,
            None => session
                .as_ref()
                .map(|s| s.access_token.clone())
                .unwrap_or_default(),
        };
        let mut client = TidalClient::new(
            api_base.as_deref().unwrap_or(DEFAULT_API_BASE),
            &token,
            session_id.as_deref().unwrap_or(""),
            &quality,
        );
        // Auto-renewal (#290): only for OAuth sessions with a refresh_token,
        // never for a legacy manually-entered token.
        if let (Some(dir), Some(sess)) = (data_dir, &session)
            && sess.can_refresh()
        {
            client.refresh = Some(RefreshCtx {
                session_path: crate::oauth::session_path(dir, &source.id)?,
                client_id: client_id
                    .clone()
                    .ok_or_else(crate::oauth::missing_client_id)?,
                token_url: token_url
                    .clone()
                    .unwrap_or_else(|| crate::oauth::DEFAULT_TIDAL_TOKEN_URL.to_string()),
            });
        }
        let http = HttpSource::new(Source {
            id: format!("{}-http", source.id),
            name: format!("{}-http", source.name),
            kind: SourceKind::Http { base_url: None },
            enabled: true,
        })?;
        Ok(TidalSource {
            source,
            client,
            http,
        })
    }
}

#[async_trait]
impl SourceBackend for TidalSource {
    fn source(&self) -> &Source {
        &self.source
    }

    async fn list(&self, rel_path: &str) -> Result<Vec<BrowseEntry>> {
        let client = self.client.clone();
        let src_id = self.source.id.clone();
        let rel = rel_path.to_string();
        tokio::task::spawn_blocking(move || list_sync(&client, &src_id, &rel))
            .await
            .map_err(|e| AurisError::other(format!("tidal list (join): {e}")))?
    }

    async fn open(&self, rel_path: &str) -> Result<Box<dyn SeekRead>> {
        let rel = rel_path.trim_matches('/').to_string();
        let track_id = rel
            .strip_prefix("track/")
            .ok_or_else(|| AurisError::InvalidUri(rel_path.to_string()))?
            .to_string();
        let client = self.client.clone();
        let url = tokio::task::spawn_blocking(move || client.track_url(&track_id).map(|(u, _)| u))
            .await
            .map_err(|e| AurisError::other(format!("tidal open (join): {e}")))??;
        Ok(Box::new(self.http.open_url(&url)?))
    }

    async fn search(&self, query: &str) -> Result<Vec<BrowseEntry>> {
        let client = self.client.clone();
        let src_id = self.source.id.clone();
        let q = query.to_string();
        tokio::task::spawn_blocking(move || search_sync(&client, &src_id, &q))
            .await
            .map_err(|e| AurisError::other(format!("tidal search (join): {e}")))?
    }

    /// #540 — resolve a track's stream URL (base64 manifest of
    /// /tracks/{id}/playbackinfopostpaywall). The URL is never sent back
    /// to the UI: the web layer only reports that playback resolution works.
    async fn test_track(&self, track_id: &str) -> Result<(String, Option<AudioFormat>)> {
        let client = self.client.clone();
        let tid = track_id.to_string();
        tokio::task::spawn_blocking(move || client.track_url(&tid))
            .await
            .map_err(|e| AurisError::other(format!("tidal test_track (join): {e}")))?
    }
}

#[cfg(test)]
mod tests;
