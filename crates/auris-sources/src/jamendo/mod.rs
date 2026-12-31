//! Jamendo source — #86: Creative Commons music via the v3.0 API
//! `api.jamendo.com/v3.0` (requires a `client_id`, free registration on
//! developer.jamendo.com). Without a configured `client_id`, the source refuses to
//! list/search, with a clear message.
//!
//! API v3.0 pitfalls observed with curl (#156):
//! - `GET /v3.0/tracks/?order=...` returns **0 results** with our client_id
//!   (popularity_month, downloads_total, …) → the root lists without `order=`.
//! - `search=` and `namesearch=` on `/v3.0/tracks/` return **0 results** →
//!   search goes through `/artists/?namesearch=` + `/albums/?namesearch=`
//!   then embedded tracks via `/artists/tracks/?id=` and `/albums/tracks/?id=`.
//! - `GET /v3.0/tracks/?trackid=<id>` is **no longer recognized** (API warning,
//!   and the result is the default 1st track, id 168) → the correct parameter
//!   is `id=<id>` (#318, checked with curl 2026-12).
//!
//! - Root: dirs `albums/` `artists/` `genres/` `playlists/` `latest/`
//!   (browse tree like jamendo.com/explore, #249)
//! - Search: `search/<q>` → artists/albums `namesearch` then their tracks
//! - Playback: `track/<id>` -> `GET /v3.0/tracks/?id=<id>&limit=1` -> `audio`
//!   (full MP3 stream, playable via the seekable HTTP reader). The signed
//!   `audio` URL (`from=` token) is disk-cached at browse time and refetched
//!   on open when stale (#318).

mod api;
mod entries;
mod listing;
#[cfg(test)]
mod tests;

use async_trait::async_trait;
use auris_core::{AurisError, BrowseEntry, Result, Source, SourceKind};
use serde_json::Value;

use crate::{SeekRead, SourceBackend, http::HttpSource};
use api::*;
use listing::{list_sync, search_sync};

fn missing_client_id() -> AurisError {
    AurisError::other(
        "Jamendo: client_id manquant — inscription gratuite sur developer.jamendo.com, \
         puis `client_id = \"…\"` dans la source (kind = \"jamendo\") de config.toml",
    )
}

/// Jamendo source: monthly popular + search + full playback (MP3, CC).
pub struct JamendoSource {
    source: Source,
    http: HttpSource,
}

impl JamendoSource {
    pub fn new(source: Source) -> Result<Self> {
        let SourceKind::Jamendo { .. } = &source.kind else {
            return Err(AurisError::other("source non jamendo"));
        };
        let http = HttpSource::new(Source {
            id: format!("{}-http", source.id),
            name: format!("{}-http", source.name),
            kind: SourceKind::Http { base_url: None },
            enabled: true,
        })?;
        Ok(JamendoSource { source, http })
    }

    fn client_id(&self) -> Result<&str> {
        match &self.source.kind {
            SourceKind::Jamendo {
                client_id: Some(id),
            } if !id.trim().is_empty() => Ok(id.trim()),
            _ => Err(missing_client_id()),
        }
    }
}

#[async_trait]
impl SourceBackend for JamendoSource {
    fn source(&self) -> &Source {
        &self.source
    }

    async fn list(&self, rel_path: &str) -> Result<Vec<BrowseEntry>> {
        let client_id = self.client_id()?.to_string();
        let src_id = self.source.id.clone();
        let rel = rel_path.to_string();
        crate::blocking(move || list_sync(&src_id, &client_id, &rel)).await?
    }

    async fn open(&self, rel_path: &str) -> Result<Box<dyn SeekRead>> {
        let client_id = self.client_id()?.to_string();
        let rel = rel_path.trim_matches('/').to_string();
        let track_id = rel
            .strip_prefix("track/")
            .ok_or_else(|| AurisError::InvalidUri(rel_path.to_string()))?
            .to_string();
        let t0 = std::time::Instant::now();
        // Fast path: the signed `audio` URL cached at browse time (#318) —
        // no API round-trip at play time.
        let cached = crate::cache::get("jamendo", &audio_cache_key(&track_id), AUDIO_URL_TTL);
        if let Some(audio) = cached
            && !audio.is_empty()
        {
            match self.http.open_url(&audio) {
                Ok(f) if f.size() > 0 => {
                    tracing::debug!(
                        "jamendo open {rel_path}: cache hit, {} ms, size={}",
                        t0.elapsed().as_millis(),
                        f.size()
                    );
                    return Ok(Box::new(f));
                }
                _ => {
                    // Stale `from=` token (or range-less answer): refetch below.
                    tracing::debug!(
                        "jamendo open {rel_path}: cached audio URL unusable, refetch ({} ms)",
                        t0.elapsed().as_millis()
                    );
                }
            }
        }
        // Fresh API call: `id=` returns exactly this track with a fresh token.
        let audio = fetch_audio_url(&client_id, &track_id, rel_path).await?;
        crate::cache::put("jamendo", &audio_cache_key(&track_id), &audio);
        let f = self.http.open_url(&audio)?;
        if f.size() == 0 {
            return Err(AurisError::other(format!(
                "jamendo: flux audio sans taille pour {rel_path} (token expire ?)"
            )));
        }
        tracing::debug!(
            "jamendo open {rel_path}: API fetch, {} ms, size={}",
            t0.elapsed().as_millis(),
            f.size()
        );
        Ok(Box::new(f))
    }

    async fn search(&self, query: &str) -> Result<Vec<BrowseEntry>> {
        let client_id = self.client_id()?.to_string();
        let src_id = self.source.id.clone();
        let q = query.to_string();
        crate::blocking(move || search_sync(&src_id, &client_id, &q)).await?
    }

    /// Cover of a track, from its list (#1138), and of an album/artist/playlist
    /// dir via the API `image` field (per-item metadata, disk-cached 24 h —
    /// #249/#246).
    fn cover_url(&self, rel_path: &str) -> Option<String> {
        if let Some(id) = crate::cache::track_id(rel_path) {
            let client_id = self.client_id().ok()?;
            return crate::cache::track_cover("jamendo", id, || {
                let body = get_json(client_id, &open_url(id))?;
                // by id: an ignored parameter answers another track (#318)
                let results = results_of(&body);
                let track = results.iter().find(|t| get_str(t, "id") == Some(id));
                Ok(track.and_then(|t| get_str(t, "image")).map(str::to_string))
            });
        }
        let rel = rel_path.trim_matches('/');
        let (kind, id) = rel.split_once('/')?;
        let endpoint = match kind {
            "album" => "albums",
            "artist" => "artists",
            "playlist" => "playlists",
            _ => return None,
        };
        let client_id = self.client_id().ok()?;
        let url = cover_meta_url(endpoint, id);
        let cache_key = format!("cover-{kind}-{id}");
        let ttl = std::time::Duration::from_secs(24 * 3600);
        let body_txt = crate::cache::get("jamendo", &cache_key, ttl).or_else(|| {
            let v = get_json(client_id, &url).ok()?;
            let txt = serde_json::to_string(&v).ok()?;
            crate::cache::put("jamendo", &cache_key, &txt);
            Some(txt)
        })?;
        let body: Value = serde_json::from_str(&body_txt).ok()?;
        let rs = results_of(&body);
        let img = rs
            .first()
            .and_then(|r| get_str(r, "image"))
            .filter(|s| !s.is_empty())?;
        Some(img.to_string())
    }
}
