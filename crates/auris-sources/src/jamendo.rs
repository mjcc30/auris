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

use async_trait::async_trait;
use auris_core::{AurisError, BrowseEntry, Result, Source, SourceKind};
use serde_json::Value;

use crate::{SeekRead, SourceBackend, http::HttpSource, make_uri};

const API: &str = "https://api.jamendo.com/v3.0";

fn http() -> reqwest::blocking::Client {
    reqwest::blocking::Client::builder()
        .connect_timeout(std::time::Duration::from_secs(10))
        .timeout(std::time::Duration::from_secs(30))
        .user_agent(concat!("auris/", env!("CARGO_PKG_VERSION"), " (jamendo)"))
        .build()
        .unwrap_or_else(|_| reqwest::blocking::Client::new())
}

fn pct(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for b in s.bytes() {
        if b.is_ascii_alphanumeric() || matches!(b, b'-' | b'.' | b'_' | b'~') {
            out.push(b as char);
        } else {
            out.push_str(&format!("%{b:02X}"));
        }
    }
    out
}

fn get_str<'a>(v: &'a Value, key: &str) -> Option<&'a str> {
    v.get(key).and_then(|x| x.as_str())
}

fn missing_client_id() -> AurisError {
    AurisError::other(
        "Jamendo: client_id manquant — inscription gratuite sur developer.jamendo.com, \
         puis `client_id = \"…\"` dans la source (kind = \"jamendo\") de config.toml",
    )
}

/// A Jamendo track = one playable entry (`track/<id>`), full MP3 stream on open.
fn track_entry(src_id: &str, t: &Value) -> Option<BrowseEntry> {
    track_entry_artist(src_id, t, None)
}

/// Same with an artist-name fallback (tracks embedded in artists/tracks, albums/tracks).
fn track_entry_artist(
    src_id: &str,
    t: &Value,
    artist_fallback: Option<&str>,
) -> Option<BrowseEntry> {
    let id = get_str(t, "id")?;
    let title = get_str(t, "name").unwrap_or("Piste");
    let artist = get_str(t, "artist_name")
        .filter(|s| !s.is_empty())
        .or(artist_fallback)
        .unwrap_or("");
    let name = if artist.is_empty() {
        title.to_string()
    } else {
        format!("{artist} — {title}")
    };
    // List/search payloads already carry the signed `audio` URL: cache it so
    // that open() needs no API round-trip at play time (#318).
    if let Some(audio) = get_str(t, "audio").filter(|a| !a.trim().is_empty()) {
        crate::cache::put("jamendo", &audio_cache_key(id), audio);
    }
    Some(BrowseEntry {
        name,
        uri: make_uri(src_id, &format!("track/{id}")),
        is_dir: false,
        size: None,
        format: None,
        is_audio: true,
        meta: None,
    })
}

fn get_json(client_id: &str, url: &str) -> Result<Value> {
    let url = format!("{url}&client_id={}", pct(client_id));
    let resp = http()
        .get(&url)
        .send()
        .map_err(|e| AurisError::other(format!("jamendo {}", crate::get_error(&url, e))))?;
    let status = resp.status();
    let body: Value = resp
        .json()
        .map_err(|e| AurisError::other(format!("jamendo (json) {}", crate::get_error(&url, e))))?;
    if !status.is_success() {
        return Err(AurisError::other(format!(
            "jamendo GET {}: HTTP {status} {}",
            auris_core::public_link(&url),
            body.get("error").and_then(|m| m.as_str()).unwrap_or("")
        )));
    }
    // API-level failures live in headers.error_message, not in a top-level
    // `error` field: without this check a bad client_id silently returns an
    // empty result list and open() would play the wrong track (#318).
    if let Some(err) = api_error(&body) {
        return Err(AurisError::other(format!(
            "jamendo GET {}: {err}",
            auris_core::public_link(&url)
        )));
    }
    Ok(body)
}

fn results_of(body: &Value) -> Vec<Value> {
    // /v3.0/* -> {"headers": …, "results": [...]}
    body.get("results")
        .and_then(|d| d.as_array())
        .cloned()
        .unwrap_or_default()
}

/// Tracks embedded in artists/tracks or albums/tracks: results[*]["tracks"][…].
fn embedded_tracks(body: &Value) -> Vec<Value> {
    results_of(body)
        .iter()
        .filter_map(|r| r.get("tracks").and_then(|t| t.as_array()))
        .flatten()
        .cloned()
        .collect()
}

// --- Canonical URLs (testable offline) — pitfalls #156: no `order=`,
// no `search=` on /tracks/, and `trackid=` (not `id=`) for a track. ---

/// Root: latest published tracks, without `order=` (any `order=` returns 0 results).
fn root_url() -> String {
    format!("{API}/tracks/?format=json&limit=50")
}

/// Track playback: `id=<id>` returns exactly that track, with its `audio` field
/// (`trackid=` is no longer a recognized parameter — #318).
fn open_url(track_id: &str) -> String {
    format!("{API}/tracks/?format=json&limit=1&id={}", pct(track_id))
}

/// Disk-cache key of the signed `audio` URL of a track (TTL below).
fn audio_cache_key(track_id: &str) -> String {
    format!("audio-{track_id}")
}

/// Signed `audio` URLs carry a `from=` token that may expire: keep them
/// 30 min max, and `open()` refetches a fresh one when the cached URL fails.
const AUDIO_URL_TTL: std::time::Duration = std::time::Duration::from_secs(30 * 60);

/// API-level error of a v3.0 response, if any: `headers.status != "success"`
/// (e.g. suspended application) or a non-empty top-level `error`.
/// Pure — unit-tested offline.
fn api_error(body: &Value) -> Option<String> {
    if let Some(err) = body.get("error").and_then(|e| e.as_str())
        && !err.is_empty()
    {
        return Some(err.to_string());
    }
    let h = body.get("headers")?;
    if h.get("status").and_then(|s| s.as_str()) == Some("success") {
        return None;
    }
    let msg = h
        .get("error_message")
        .and_then(|m| m.as_str())
        .unwrap_or("")
        .trim()
        .to_string();
    Some(if msg.is_empty() {
        "jamendo: API status != success".to_string()
    } else {
        format!("jamendo: {msg}")
    })
}

/// Signed `audio` URL of `track_id` in a `/tracks/?id=` response: the result
/// whose `id` matches, else the 1st result. Pure — unit-tested offline.
fn audio_of(body: &Value, track_id: &str) -> Option<String> {
    let results = results_of(body);
    let first = results
        .iter()
        .find(|t| get_str(t, "id") == Some(track_id))
        .or_else(|| results.first())?;
    get_str(first, "audio")
        .filter(|a| !a.trim().is_empty())
        .map(|a| a.to_string())
}

/// Fetches a fresh signed `audio` URL for `track_id` via `/tracks/?id=`.
async fn fetch_audio_url(client_id: &str, track_id: &str, rel_path: &str) -> Result<String> {
    let cid = client_id.to_string();
    let want = track_id.to_string();
    let body = tokio::task::spawn_blocking(move || get_json(&cid, &open_url(&want)))
        .await
        .map_err(|e| AurisError::other(format!("jamendo open (join): {e}")))??;
    audio_of(&body, track_id)
        .ok_or_else(|| AurisError::other(format!("jamendo: pas de flux audio pour {rel_path}")))
}

/// Search: namesearch on artists and albums (search/namesearch on /tracks/ = 0 results).
fn search_index_urls(q: &str) -> Vec<String> {
    vec![
        format!("{API}/artists/?format=json&limit=8&namesearch={}", pct(q)),
        format!("{API}/albums/?format=json&limit=8&namesearch={}", pct(q)),
    ]
}

/// Tracks of an artist (result = the artist, with embedded `tracks` field).
fn artist_tracks_url(artist_id: &str) -> String {
    format!(
        "{API}/artists/tracks/?format=json&id={}&limit=10",
        pct(artist_id)
    )
}

/// Tracks of an album (result = the album, with embedded `tracks` field).
fn album_tracks_url(album_id: &str) -> String {
    format!(
        "{API}/albums/tracks/?format=json&id={}&limit=10",
        pct(album_id)
    )
}

// --- Explore browsing (#249): albums / artists / genres / playlists ---

/// Album listing (dirs `album/<id>`).
fn albums_url() -> String {
    format!("{API}/albums/?format=json&limit=50")
}

/// Artist listing (dirs `artist/<id>`).
fn artists_url() -> String {
    format!("{API}/artists/?format=json&limit=50")
}

/// Tag/genre listing (dirs `genre/<tag>`).
fn genres_url() -> String {
    format!("{API}/tags/?format=json&limit=50")
}

/// Playlist listing (dirs `playlist/<id>`).
fn playlists_url() -> String {
    format!("{API}/playlists/?format=json&limit=50")
}

/// Tracks of a genre: `tags=<tag>` on /tracks/.
fn genre_tracks_url(tag: &str) -> String {
    format!("{API}/tracks/?format=json&limit=50&tags={}", pct(tag))
}

/// Tracks of a playlist (result = the playlist, with embedded `tracks`).
fn playlist_tracks_url(playlist_id: &str) -> String {
    format!(
        "{API}/playlists/tracks/?format=json&id={}&limit=50",
        pct(playlist_id)
    )
}

/// Metadata of an album/artist/playlist for its cover (`image`), #249.
fn cover_meta_url(endpoint: &str, id: &str) -> String {
    format!(
        "{API}/{endpoint}/?format=json&limit=1&id={}&imagesize=200",
        pct(id)
    )
}

fn search_sync(src_id: &str, client_id: &str, query: &str) -> Result<Vec<BrowseEntry>> {
    let q = query.trim();
    if q.is_empty() {
        return Ok(vec![]);
    }
    let mut out: Vec<BrowseEntry> = Vec::new();
    let mut seen: std::collections::HashSet<String> = std::collections::HashSet::new();
    let urls = search_index_urls(q);
    // 1) matching artists -> their embedded tracks
    if let Ok(body) = get_json(client_id, &urls[0]) {
        for a in results_of(&body).iter().take(5) {
            let Some(aid) = get_str(a, "id") else {
                continue;
            };
            let aname = get_str(a, "name");
            if let Ok(tb) = get_json(client_id, &artist_tracks_url(aid)) {
                for t in embedded_tracks(&tb) {
                    if let Some(id) = get_str(&t, "id")
                        && seen.insert(id.to_string())
                        && let Some(e) = track_entry_artist(src_id, &t, aname)
                    {
                        out.push(e);
                    }
                    if out.len() >= 30 {
                        return Ok(out);
                    }
                }
            }
        }
    }
    // 2) matching albums -> their embedded tracks
    if let Ok(body) = get_json(client_id, &urls[1]) {
        for a in results_of(&body).iter().take(5) {
            let Some(alid) = get_str(a, "id") else {
                continue;
            };
            let aname = get_str(a, "artist_name");
            if let Ok(tb) = get_json(client_id, &album_tracks_url(alid)) {
                for t in embedded_tracks(&tb) {
                    if let Some(id) = get_str(&t, "id")
                        && seen.insert(id.to_string())
                        && let Some(e) = track_entry_artist(src_id, &t, aname)
                    {
                        out.push(e);
                    }
                    if out.len() >= 30 {
                        return Ok(out);
                    }
                }
            }
        }
    }
    Ok(out)
}

/// Navigation directory.
fn dir_entry(src_id: &str, rel: &str, name: &str) -> BrowseEntry {
    BrowseEntry {
        name: name.to_string(),
        uri: make_uri(src_id, rel),
        is_dir: true,
        size: None,
        format: None,
        is_audio: false,
        meta: None,
    }
}

/// Album dir: `album/<id>`, label "artist — album".
fn album_dir(src_id: &str, a: &Value) -> Option<BrowseEntry> {
    let id = get_str(a, "id")?;
    let name = get_str(a, "name").unwrap_or("Album");
    let artist = get_str(a, "artist_name").unwrap_or("");
    let label = if artist.is_empty() {
        name.to_string()
    } else {
        format!("{artist} — {name}")
    };
    Some(dir_entry(src_id, &format!("album/{id}"), &label))
}

/// Artist dir: `artist/<id>`.
fn artist_dir(src_id: &str, a: &Value) -> Option<BrowseEntry> {
    let id = get_str(a, "id")?;
    let name = get_str(a, "name").unwrap_or("Artiste");
    Some(dir_entry(src_id, &format!("artist/{id}"), name))
}

/// Genre dir: `genre/<tag>` (`name` field of /tags/).
fn genre_dir(src_id: &str, g: &Value) -> Option<BrowseEntry> {
    let tag = get_str(g, "name").filter(|s| !s.is_empty())?;
    Some(dir_entry(src_id, &format!("genre/{}", pct(tag)), tag))
}

/// Playlist dir: `playlist/<id>`, label "user — title" when possible.
fn playlist_dir(src_id: &str, p: &Value) -> Option<BrowseEntry> {
    let id = get_str(p, "id")?;
    let name = get_str(p, "name").unwrap_or("Playlist");
    let user = get_str(p, "user_name").unwrap_or("");
    let label = if user.is_empty() {
        name.to_string()
    } else {
        format!("{user} — {name}")
    };
    Some(dir_entry(src_id, &format!("playlist/{id}"), &label))
}

/// Embedded tracks of an album/artist/playlist result, with artist fallback.
fn embedded_tracks_named(
    src_id: &str,
    body: &Value,
    artist_fallback: Option<&str>,
) -> Vec<BrowseEntry> {
    embedded_tracks(body)
        .iter()
        .filter_map(|t| track_entry_artist(src_id, t, artist_fallback))
        .collect()
}

fn list_sync(src_id: &str, client_id: &str, rel_path: &str) -> Result<Vec<BrowseEntry>> {
    let rel = rel_path.trim_matches('/');
    match rel {
        // root = explore tree (#249)
        "" => Ok(vec![
            dir_entry(src_id, "albums", "Albums"),
            dir_entry(src_id, "artists", "Artistes"),
            dir_entry(src_id, "genres", "Genres"),
            dir_entry(src_id, "playlists", "Playlists"),
            dir_entry(src_id, "latest", "Derniers titres"),
        ]),
        // latest published tracks (no `order=`: returns 0 results, #156)
        "latest" => {
            let body = get_json(client_id, &root_url())?;
            Ok(results_of(&body)
                .iter()
                .filter_map(|t| track_entry(src_id, t))
                .collect())
        }
        "albums" => {
            let body = get_json(client_id, &albums_url())?;
            Ok(results_of(&body)
                .iter()
                .filter_map(|a| album_dir(src_id, a))
                .collect())
        }
        "artists" => {
            let body = get_json(client_id, &artists_url())?;
            Ok(results_of(&body)
                .iter()
                .filter_map(|a| artist_dir(src_id, a))
                .collect())
        }
        "genres" => {
            let body = get_json(client_id, &genres_url())?;
            Ok(results_of(&body)
                .iter()
                .filter_map(|g| genre_dir(src_id, g))
                .collect())
        }
        "playlists" => {
            let body = get_json(client_id, &playlists_url())?;
            Ok(results_of(&body)
                .iter()
                .filter_map(|p| playlist_dir(src_id, p))
                .collect())
        }
        other => {
            if let Some(id) = other.strip_prefix("album/") {
                let body = get_json(client_id, &album_tracks_url(id))?;
                let rs = results_of(&body);
                let artist = rs.first().and_then(|a| get_str(a, "artist_name"));
                return Ok(embedded_tracks_named(src_id, &body, artist));
            }
            if let Some(id) = other.strip_prefix("artist/") {
                let body = get_json(client_id, &artist_tracks_url(id))?;
                let rs = results_of(&body);
                let artist = rs.first().and_then(|a| get_str(a, "name"));
                return Ok(embedded_tracks_named(src_id, &body, artist));
            }
            if let Some(tag) = other.strip_prefix("genre/") {
                let body = get_json(client_id, &genre_tracks_url(&crate::percent_decode(tag)))?;
                return Ok(results_of(&body)
                    .iter()
                    .filter_map(|t| track_entry(src_id, t))
                    .collect());
            }
            if let Some(id) = other.strip_prefix("playlist/") {
                let body = get_json(client_id, &playlist_tracks_url(id))?;
                return Ok(embedded_tracks_named(src_id, &body, None));
            }
            if let Some(q) = other.strip_prefix("search/") {
                return search_sync(src_id, client_id, &crate::percent_decode(q));
            }
            Err(AurisError::other(format!(
                "chemin jamendo inconnu: {rel_path}"
            )))
        }
    }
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
        tokio::task::spawn_blocking(move || list_sync(&src_id, &client_id, &rel))
            .await
            .map_err(|e| AurisError::other(format!("jamendo list (join): {e}")))?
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
        tokio::task::spawn_blocking(move || search_sync(&src_id, &client_id, &q))
            .await
            .map_err(|e| AurisError::other(format!("jamendo search (join): {e}")))?
    }

    /// Cover of an album/artist/playlist dir via the API `image` field
    /// (per-item metadata, disk-cached 24 h — #249/#246).
    fn cover_url(&self, rel_path: &str) -> Option<String> {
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

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn track_entry_nom_artiste_titre() {
        let t = json!({"id": "1871631", "name": "Sunrise", "artist_name": "Some Artist"});
        let e = track_entry("jm", &t).unwrap();
        assert!(e.is_audio);
        assert_eq!(e.name, "Some Artist — Sunrise");
        assert_eq!(e.uri, "src://jm/track/1871631");
    }

    #[test]
    fn track_entry_sans_id_rejetee() {
        assert!(track_entry("jm", &json!({"name": "x"})).is_none());
    }

    #[test]
    fn results_of_results() {
        let body = json!({"headers": {}, "results": [{"id": "1"}, {"id": "2"}]});
        assert_eq!(results_of(&body).len(), 2);
        assert!(results_of(&json!({"error": "bad client_id"})).is_empty());
    }

    #[test]
    fn source_sans_client_id_message_clair() {
        let src = Source {
            id: "jm".into(),
            name: "Jamendo".into(),
            kind: SourceKind::Jamendo { client_id: None },
            enabled: true,
        };
        let s = JamendoSource::new(src).unwrap();
        let err = s.client_id().unwrap_err().to_string();
        assert!(err.contains("client_id manquant"), "{err}");
        assert!(err.contains("developer.jamendo.com"), "{err}");
    }

    #[test]
    fn source_kind_serde() {
        let src: Source = serde_json::from_str(
            r#"{"id":"j","name":"Jamendo","enabled":true,"kind":"jamendo","client_id":"abc123"}"#,
        )
        .unwrap();
        assert!(matches!(
            src.kind,
            SourceKind::Jamendo {
                client_id: Some(ref id)
            } if id == "abc123"
        ));
        // without client_id -> None (backward compatible)
        let src2: Source =
            serde_json::from_str(r#"{"id":"j","name":"Jamendo","enabled":true,"kind":"jamendo"}"#)
                .unwrap();
        assert!(matches!(src2.kind, SourceKind::Jamendo { client_id: None }));
        let s = serde_json::to_string(&src).unwrap();
        assert!(s.contains(r#""kind":"jamendo""#), "{s}");
    }

    #[test]
    fn chemin_inconnu() {
        assert!(list_sync("jm", "cid", "nimportequoi").is_err());
    }

    // --- #156: API v3.0 pitfalls observed with curl ---

    #[test]
    fn racine_sans_order() {
        // any `order=` returns 0 results with our client_id
        let u = root_url();
        assert!(u.contains("/tracks/"), "{u}");
        assert!(!u.contains("order="), "{u}");
        assert!(u.contains("limit=50"), "{u}");
    }

    #[test]
    fn ouverture_avec_id_pas_trackid() {
        // #318 (curl 2026-12): `trackid=` is no longer recognized on
        // /tracks/ (API warning, result = default track 168); `id=` returns
        // exactly the requested track with its `audio` field.
        let u = open_url("168");
        assert!(u.contains("id=168"), "{u}");
        assert!(!u.contains("trackid="), "{u}");
    }

    #[test]
    fn api_error_rien_sur_succes() {
        let ok = json!({"headers": {"status": "success", "code": 0}, "results": []});
        assert!(api_error(&ok).is_none());
        // top-level `error` (legacy shape)
        let legacy = json!({"error": "bad client_id", "results": []});
        assert_eq!(api_error(&legacy).as_deref(), Some("bad client_id"));
    }

    #[test]
    fn api_error_entete_failed() {
        // suspended application: the message is in headers.error_message,
        // NOT in a top-level `error` field — must not pass silently (#318)
        let body = json!({
            "headers": {"status": "failed", "code": 11,
                        "error_message": "Suspended Application Error"},
            "results": []
        });
        let e = api_error(&body).expect("must be an error");
        assert!(e.contains("Suspended Application Error"), "{e}");
        // no headers at all -> no error (not an API failure envelope)
        assert!(api_error(&json!({"results": []})).is_none());
        // failed without message
        let body2 = json!({"headers": {"status": "failed"}, "results": []});
        assert!(api_error(&body2).unwrap().contains("status != success"));
    }

    #[test]
    fn audio_of_trouve_la_bonne_piste() {
        let body = json!({"headers": {"status": "success"}, "results": [
            {"id": "1", "audio": "https://cdn/1.mp3"},
            {"id": "1848357", "audio": "https://cdn/1848357.mp3"}
        ]});
        assert_eq!(
            audio_of(&body, "1848357").as_deref(),
            Some("https://cdn/1848357.mp3")
        );
        // unknown id -> 1st result fallback
        assert_eq!(audio_of(&body, "999").as_deref(), Some("https://cdn/1.mp3"));
        // empty results / missing audio -> None
        assert!(audio_of(&json!({"results": []}), "1").is_none());
        assert!(audio_of(&json!({"results": [{"id": "1"}]}), "1").is_none());
        assert!(audio_of(&json!({"results": [{"id": "1", "audio": "  "}]}), "1").is_none());
    }

    #[test]
    fn audio_cache_key_stable() {
        assert_eq!(audio_cache_key("1848357"), "audio-1848357");
    }

    #[test]
    fn recherche_via_artists_albums_namesearch() {
        // `search=`/`namesearch=` on /tracks/ return 0 results
        let urls = search_index_urls("rock");
        assert_eq!(urls.len(), 2);
        assert!(
            urls[0].contains("/artists/") && urls[0].contains("namesearch=rock"),
            "{}",
            urls[0]
        );
        assert!(
            urls[1].contains("/albums/") && urls[1].contains("namesearch=rock"),
            "{}",
            urls[1]
        );
        assert!(
            artist_tracks_url("152").contains("/artists/tracks/")
                && artist_tracks_url("152").contains("id=152")
        );
        assert!(
            album_tracks_url("96").contains("/albums/tracks/")
                && album_tracks_url("96").contains("id=96")
        );
    }

    #[test]
    fn embedded_tracks_extrait_le_champ_tracks() {
        let body = json!({
            "headers": {"status": "success"},
            "results": [{"id": "152", "name": "Fish Bone Rocket", "tracks": [
                {"id": "44639", "name": "Ta Liberté", "audio": "https://…/trackid=44639"},
                {"id": "44640", "name": "Shazaam", "audio": "https://…/trackid=44640"}
            ]}]
        });
        let t = embedded_tracks(&body);
        assert_eq!(t.len(), 2);
        assert_eq!(get_str(&t[0], "id"), Some("44639"));
        // response without tracks field -> nothing
        assert!(embedded_tracks(&json!({"results": [{"id": "1"}]})).is_empty());
        assert!(embedded_tracks(&json!({})).is_empty());
    }

    // --- explore browsing (#249) ---

    #[test]
    fn racine_explore_dossiers() {
        // the root lists explore dirs, not tracks; list_sync("") would hit
        // the network, so check the dir builders directly
        let rel = "";
        let d = dir_entry("jm", "albums", "Albums");
        assert!(d.is_dir);
        assert_eq!(d.uri, "src://jm/albums");
        let a = album_dir("jm", &json!({"id": "96", "name": "A", "artist_name": "B"})).unwrap();
        assert_eq!(a.uri, "src://jm/album/96");
        assert_eq!(a.name, "B — A");
        assert!(a.is_dir);
        assert_eq!(
            artist_dir("jm", &json!({"id": "152", "name": "X"}))
                .unwrap()
                .uri,
            "src://jm/artist/152"
        );
        assert_eq!(
            genre_dir("jm", &json!({"name": "rock"})).unwrap().uri,
            "src://jm/genre/rock"
        );
        assert_eq!(
            playlist_dir("jm", &json!({"id": "7", "name": "P", "user_name": "u"}))
                .unwrap()
                .name,
            "u — P"
        );
        let _ = rel;
    }

    #[test]
    fn urls_explore() {
        assert!(albums_url().contains("/albums/?") && albums_url().contains("limit=50"));
        assert!(artists_url().contains("/artists/?"));
        assert!(genres_url().contains("/tags/?"));
        assert!(playlists_url().contains("/playlists/?"));
        assert!(
            genre_tracks_url("hip hop").contains("tags=hip%20hop"),
            "{}",
            genre_tracks_url("hip hop")
        );
        assert!(
            playlist_tracks_url("7").contains("/playlists/tracks/")
                && playlist_tracks_url("7").contains("id=7")
        );
        assert!(
            cover_meta_url("albums", "96").contains("/albums/?")
                && cover_meta_url("albums", "96").contains("imagesize=200")
        );
    }

    #[test]
    fn cover_url_chemin_inconnu() {
        let src = Source {
            id: "jm".into(),
            name: "Jamendo".into(),
            kind: SourceKind::Jamendo {
                client_id: Some("abc".into()),
            },
            enabled: true,
        };
        let s = JamendoSource::new(src).unwrap();
        assert_eq!(s.cover_url(""), None);
        assert_eq!(s.cover_url("genre/rock"), None);
        assert_eq!(s.cover_url("track/123"), None);
    }

    #[test]
    fn track_entry_artiste_de_repli() {
        // embedded track without artist_name -> fallback to the parent artist's name
        let t = json!({"id": "44639", "name": "Ta Liberté", "audio": "https://…"});
        let e = track_entry_artist("jm", &t, Some("Fish Bone Rocket")).unwrap();
        assert_eq!(e.name, "Fish Bone Rocket — Ta Liberté");
        assert_eq!(e.uri, "src://jm/track/44639");
        // artist_name takes precedence over the fallback
        let t2 = json!({"id": "1", "name": "X", "artist_name": "A"});
        assert_eq!(
            track_entry_artist("jm", &t2, Some("B")).unwrap().name,
            "A — X"
        );
    }
}
