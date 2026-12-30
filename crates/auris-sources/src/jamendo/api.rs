//! Jamendo v3.0 API: requests, addresses and answers.

use auris_core::{AurisError, Result};
use serde_json::Value;

pub(super) const API: &str = "https://api.jamendo.com/v3.0";

pub(super) fn http() -> reqwest::blocking::Client {
    reqwest::blocking::Client::builder()
        .connect_timeout(std::time::Duration::from_secs(10))
        .timeout(std::time::Duration::from_secs(30))
        .user_agent(concat!("auris/", env!("CARGO_PKG_VERSION"), " (jamendo)"))
        .build()
        .unwrap_or_else(|_| reqwest::blocking::Client::new())
}

pub(super) fn pct(s: &str) -> String {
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

pub(super) fn get_str<'a>(v: &'a Value, key: &str) -> Option<&'a str> {
    v.get(key).and_then(|x| x.as_str())
}

pub(super) fn get_json(client_id: &str, url: &str) -> Result<Value> {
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

pub(super) fn results_of(body: &Value) -> Vec<Value> {
    // /v3.0/* -> {"headers": …, "results": [...]}
    body.get("results")
        .and_then(|d| d.as_array())
        .cloned()
        .unwrap_or_default()
}

/// Tracks embedded in artists/tracks or albums/tracks: results[*]["tracks"][…].
pub(super) fn embedded_tracks(body: &Value) -> Vec<Value> {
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
pub(super) fn root_url() -> String {
    format!("{API}/tracks/?format=json&limit=50")
}

/// Track playback: `id=<id>` returns exactly that track, with its `audio` field
/// (`trackid=` is no longer a recognized parameter — #318).
pub(super) fn open_url(track_id: &str) -> String {
    format!("{API}/tracks/?format=json&limit=1&id={}", pct(track_id))
}

/// Disk-cache key of the signed `audio` URL of a track (TTL below).
pub(super) fn audio_cache_key(track_id: &str) -> String {
    format!("audio-{track_id}")
}

/// Signed `audio` URLs carry a `from=` token that may expire: keep them
/// 30 min max, and `open()` refetches a fresh one when the cached URL fails.
pub(super) const AUDIO_URL_TTL: std::time::Duration = std::time::Duration::from_secs(30 * 60);

/// API-level error of a v3.0 response, if any: `headers.status != "success"`
/// (e.g. suspended application) or a non-empty top-level `error`.
/// Pure — unit-tested offline.
pub(super) fn api_error(body: &Value) -> Option<String> {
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
pub(super) fn audio_of(body: &Value, track_id: &str) -> Option<String> {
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
pub(super) async fn fetch_audio_url(
    client_id: &str,
    track_id: &str,
    rel_path: &str,
) -> Result<String> {
    let cid = client_id.to_string();
    let want = track_id.to_string();
    let body = crate::blocking(move || get_json(&cid, &open_url(&want))).await??;
    audio_of(&body, track_id)
        .ok_or_else(|| AurisError::other(format!("jamendo: pas de flux audio pour {rel_path}")))
}

/// Search: namesearch on artists and albums (search/namesearch on /tracks/ = 0 results).
pub(super) fn search_index_urls(q: &str) -> Vec<String> {
    vec![
        format!("{API}/artists/?format=json&limit=8&namesearch={}", pct(q)),
        format!("{API}/albums/?format=json&limit=8&namesearch={}", pct(q)),
    ]
}

/// Tracks of an artist (result = the artist, with embedded `tracks` field).
pub(super) fn artist_tracks_url(artist_id: &str) -> String {
    format!(
        "{API}/artists/tracks/?format=json&id={}&limit=10",
        pct(artist_id)
    )
}

/// Tracks of an album (result = the album, with embedded `tracks` field).
pub(super) fn album_tracks_url(album_id: &str) -> String {
    format!(
        "{API}/albums/tracks/?format=json&id={}&limit=10",
        pct(album_id)
    )
}

// --- Explore browsing (#249): albums / artists / genres / playlists ---

/// Album listing (dirs `album/<id>`).
pub(super) fn albums_url() -> String {
    format!("{API}/albums/?format=json&limit=50")
}

/// Artist listing (dirs `artist/<id>`).
pub(super) fn artists_url() -> String {
    format!("{API}/artists/?format=json&limit=50")
}

/// Tag/genre listing (dirs `genre/<tag>`).
pub(super) fn genres_url() -> String {
    format!("{API}/tags/?format=json&limit=50")
}

/// Playlist listing (dirs `playlist/<id>`).
pub(super) fn playlists_url() -> String {
    format!("{API}/playlists/?format=json&limit=50")
}

/// Tracks of a genre: `tags=<tag>` on /tracks/.
pub(super) fn genre_tracks_url(tag: &str) -> String {
    format!("{API}/tracks/?format=json&limit=50&tags={}", pct(tag))
}

/// Tracks of a playlist (result = the playlist, with embedded `tracks`).
pub(super) fn playlist_tracks_url(playlist_id: &str) -> String {
    format!(
        "{API}/playlists/tracks/?format=json&id={}&limit=50",
        pct(playlist_id)
    )
}

/// Metadata of an album/artist/playlist for its cover (`image`), #249.
pub(super) fn cover_meta_url(endpoint: &str, id: &str) -> String {
    format!(
        "{API}/{endpoint}/?format=json&limit=1&id={}&imagesize=200",
        pct(id)
    )
}
