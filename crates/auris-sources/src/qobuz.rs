//! Qobuz source (#25) — community API + personal account.
//!
//! Authentification : `POST {base}/user/login` (app_id + user + password)
//! returns a `user_auth_token`; the following calls send the headers
//! `X-App-Id`, `X-App-Secret`, `X-User-Auth-Token`. The app_id is the public
//! web player's one; app_id/app_secret can be overridden in the source.
//!
//! Playback: signed (md5) `GET {base}/track/getFileUrl` returns a temporary
//! HTTP URL — playback then goes through the usual seekable HTTP reader
//! (`HttpSource::open_url`). Tracks are addressed by the URI
//! `src://<id>/track/<track_id>` resolved at playback time (token refreshed if
//! necessary). Without an app_secret override, the signing key is read from the
//! web player (`qobuz/bundle.rs`, #580).

mod bundle;
mod client;
mod entries;
mod listing;

use async_trait::async_trait;
use auris_core::{AudioFormat, AurisError, BrowseEntry, Result, Source, SourceKind};

use crate::{SeekRead, SourceBackend, http::HttpSource};
use client::QobuzClient;
use entries::*;
use listing::*;

pub const DEFAULT_API_BASE: &str = "https://www.qobuz.com/api.json/0.2";
/// public app_id of the Qobuz web player (overridable in the source).
pub const DEFAULT_APP_ID: &str = "798273057";

/// Qobuz source: navigation + playback of tracks resolved on the fly.
pub struct QobuzSource {
    source: Source,
    client: QobuzClient,
    /// Seekable HTTP reader for Qobuz streams (signed URLs).
    http: HttpSource,
}

impl QobuzSource {
    pub fn new(source: Source) -> Result<Self> {
        Self::new_with_data_dir(source, None)
    }

    /// `data_dir` enables the pasted-token session file
    /// (`<data-dir>/oauth/<id>.json`, #289) when the source has no
    /// user/password — Qobuz has no public OAuth redirect, so the user pastes
    /// the `user_auth_token` of their play.qobuz.com session.
    pub fn new_with_data_dir(source: Source, data_dir: Option<&std::path::Path>) -> Result<Self> {
        let (user, password, quality, app_id, app_secret, api_base) = match &source.kind {
            SourceKind::Qobuz {
                user,
                password,
                quality,
                app_id,
                app_secret,
                api_base,
            } => (
                user.clone(),
                password.clone(),
                quality.clone(),
                app_id.clone(),
                app_secret.clone(),
                api_base.clone(),
            ),
            _ => return Err(AurisError::other("source non qobuz")),
        };
        let api_base = api_base.as_deref().unwrap_or(DEFAULT_API_BASE);
        let client = if !user.trim().is_empty() && !password.is_empty() {
            QobuzClient::new(
                api_base,
                app_id
                    .as_deref()
                    .filter(|s| !s.is_empty())
                    .unwrap_or(DEFAULT_APP_ID),
                app_secret.as_deref().unwrap_or(""),
                &user,
                &password,
                &quality,
            )
        } else {
            // Token mode (#289): the session file carries the pasted
            // user_auth_token (and optional app_id/app_secret overrides).
            let session = data_dir
                .and_then(|dir| crate::oauth::session_path(dir, &source.id).ok())
                .and_then(|p| crate::oauth::load_session(&p).ok());
            let token = session
                .as_ref()
                .and_then(|s| s.qobuz_user_auth_token.clone())
                .filter(|t| !t.trim().is_empty());
            // No pasted token yet: degraded mode — the source is stored and
            // builds, API calls answer "not connected" until a token is pasted.
            let token = token.unwrap_or_default();
            let app_id = session
                .as_ref()
                .and_then(|s| s.qobuz_app_id.clone())
                .filter(|s| !s.is_empty())
                .or_else(|| app_id.clone().filter(|s| !s.is_empty()))
                .unwrap_or_else(|| DEFAULT_APP_ID.to_string());
            let app_secret = session
                .as_ref()
                .and_then(|s| s.qobuz_app_secret.clone())
                .filter(|s| !s.is_empty())
                .or_else(|| app_secret.clone())
                .unwrap_or_default();
            QobuzClient::with_token(api_base, &app_id, &app_secret, &token, &quality)
        };
        let http = HttpSource::new(Source {
            id: format!("{}-http", source.id),
            name: format!("{}-http", source.name),
            kind: SourceKind::Http { base_url: None },
            enabled: true,
        })?;
        Ok(QobuzSource {
            source,
            client,
            http,
        })
    }
}

#[async_trait]
impl SourceBackend for QobuzSource {
    fn source(&self) -> &Source {
        &self.source
    }

    async fn list(&self, rel_path: &str) -> Result<Vec<BrowseEntry>> {
        let client = self.client.clone();
        let src_id = self.source.id.clone();
        let rel = rel_path.to_string();
        tokio::task::spawn_blocking(move || list_sync(&client, &src_id, &rel))
            .await
            .map_err(|e| AurisError::other(format!("qobuz list (join): {e}")))?
    }

    async fn stat(&self, rel_path: &str) -> Result<Option<BrowseEntry>> {
        let client = self.client.clone();
        let src_id = self.source.id.clone();
        let rel = rel_path.to_string();
        tokio::task::spawn_blocking(move || stat_sync(&client, &src_id, &rel))
            .await
            .map_err(|e| AurisError::other(format!("qobuz stat (join): {e}")))?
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
            .map_err(|e| AurisError::other(format!("qobuz open (join): {e}")))??;
        Ok(Box::new(self.http.open_url(&url)?))
    }

    async fn search(&self, query: &str) -> Result<Vec<BrowseEntry>> {
        let client = self.client.clone();
        let src_id = self.source.id.clone();
        let q = query.to_string();
        tokio::task::spawn_blocking(move || search_sync(&client, &src_id, &q))
            .await
            .map_err(|e| AurisError::other(format!("qobuz search (join): {e}")))?
    }

    /// #538 — resolve a signed stream URL for one track (signed
    /// /track/getFileUrl). The URL is never sent back to the UI: the web
    /// layer only reports that playback resolution works.
    async fn test_track(&self, track_id: &str) -> Result<(String, Option<AudioFormat>)> {
        let client = self.client.clone();
        let tid = track_id.to_string();
        tokio::task::spawn_blocking(move || client.track_url(&tid))
            .await
            .map_err(|e| AurisError::other(format!("qobuz test_track (join): {e}")))?
    }

    /// Cover of an album/track/artist/playlist/label/award/story entry
    /// (#510): served from the listing cache when possible, else one API
    /// call, disk-cached 24 h like jamendo (#246).
    fn cover_url(&self, rel_path: &str) -> Option<String> {
        let rel = rel_path.trim_matches('/');
        let (kind, id) = rel.split_once('/')?;
        if let Some(u) = cached_cover(kind, id) {
            return Some(u);
        }
        let url = match kind {
            "album" => self
                .client
                .get("/album/get", &[("album_id", id.to_string())])
                .ok()
                .and_then(|b| image_of(&b)),
            "track" => self
                .client
                .get("/track/get", &[("track_id", id.to_string())])
                .ok()
                .and_then(|b| b.get("album").and_then(image_of).or_else(|| image_of(&b))),
            "artist" => self
                .client
                .get("/artist/get", &[("artist_id", id.to_string())])
                .ok()
                .and_then(|b| image_of(&b)),
            "playlist" => self
                .client
                .get("/playlist/get", &[("playlist_id", id.to_string())])
                .ok()
                .and_then(|b| playlist_image_of(&b)),
            "label" => self
                .client
                .get("/label/page", &[("label_id", id.to_string())])
                .ok()
                .and_then(|b| image_of(&b)),
            "award" => self
                .client
                .get("/award/page", &[("award_id", id.to_string())])
                .ok()
                .and_then(|b| image_of(&b)),
            // story: prefilled by listings — there is no single-story endpoint
            _ => None,
        }?;
        cache_cover(kind, id, Some(url.clone()));
        Some(url)
    }

    /// Magazine articles are non-audio entries: keep them in browse (#510).
    fn browse_keeps_non_audio(&self) -> bool {
        true
    }
}

#[cfg(test)]
mod tests;
