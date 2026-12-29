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

use async_trait::async_trait;
use auris_core::{
    AudioFormat, AurisError, BrowseEntry, Codec, MutexExt, Result, Source, SourceKind,
};
use serde_json::Value;

use crate::{SeekRead, SourceBackend, http::HttpSource, make_uri};

pub const DEFAULT_API_BASE: &str = "https://api.tidal.com/v1";

/// Tidal quality requested according to the setting.
fn playback_quality(quality: &str) -> &'static str {
    match quality.to_lowercase().as_str() {
        "low" => "LOW",
        "high" => "HIGH",
        "hires" | "auto" => "HI_RES_LOSSLESS",
        _ => "LOSSLESS",
    }
}

/// `immersiveaudio=false` asks Tidal for the plain stereo stream: without it,
/// playbackinfopostpaywall returns the Dolby Atmos stream at *every* quality
/// for tracks that have one. Only "auto" (best available) keeps Atmos when
/// available — #290.
fn immersive_audio_param(quality: &str) -> Option<(&'static str, &'static str)> {
    match quality.to_lowercase().as_str() {
        "auto" | "" => None,
        _ => Some(("immersiveaudio", "false")),
    }
}

/// Approximate audio format according to the Tidal quality.
fn format_for_quality(sound_quality: &str) -> AudioFormat {
    match sound_quality {
        // LOW / HIGH are AAC (64 / 320 kbps) — decoded to 44,1 kHz PCM.
        "LOW" | "HIGH" => AudioFormat::Pcm {
            sample_rate: 44100,
            bits: 16,
            channels: 2,
            codec: Some(Codec::Aac),
        },
        "LOSSLESS" => AudioFormat::Pcm {
            sample_rate: 44100,
            bits: 16,
            channels: 2,
            codec: Some(Codec::Flac),
        },
        // HI_RES / HI_RES_LOSSLESS: FLAC 24-bit up to 192 kHz (MQA included).
        _ => AudioFormat::Pcm {
            sample_rate: 192000,
            bits: 24,
            channels: 2,
            codec: Some(Codec::Flac),
        },
    }
}

/// Minimal base64 decoder (standard + URL-safe alphabet, optional padding).
fn b64_decode(s: &str) -> Option<Vec<u8>> {
    let mut table = [255u8; 256];
    for (i, b) in b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/"
        .iter()
        .enumerate()
    {
        table[*b as usize] = i as u8;
    }
    table[b'-' as usize] = 62;
    table[b'_' as usize] = 63;
    let bytes: Vec<u8> = s.bytes().filter(|b| !b" \r\n\t=\r".contains(b)).collect();
    let mut out = Vec::with_capacity(bytes.len() * 3 / 4);
    let mut acc: u32 = 0;
    let mut nbits = 0;
    for b in bytes {
        let v = table[b as usize];
        if v == 255 {
            return None;
        }
        acc = (acc << 6) | v as u32;
        nbits += 6;
        if nbits >= 8 {
            nbits -= 8;
            out.push((acc >> nbits) as u8);
        }
    }
    Some(out)
}

/// Extracts the user id from a Tidal session JWT (payload, claim `uid` of
/// tidal.com tokens, `userId` or `user.id`) — fallback if `/sessions` does not answer.
fn user_id_from_jwt(token: &str) -> Option<String> {
    let payload = token.split('.').nth(1)?;
    let bytes = b64_decode(payload)?;
    let v: Value = serde_json::from_slice(&bytes).ok()?;
    v.get("uid")
        .or_else(|| v.get("userId"))
        .and_then(|x| x.as_u64().map(|n| n.to_string()))
        .or_else(|| {
            v.get("user")
                .and_then(|u| u.get("id"))
                .and_then(|x| x.as_u64().map(|n| n.to_string()))
        })
}

fn get_str(v: &Value, key: &str) -> Option<String> {
    v.get(key).and_then(|x| {
        x.as_str()
            .map(|s| s.to_string())
            .or_else(|| x.as_u64().map(|n| n.to_string()))
    })
}

fn get_u64(v: &Value, key: &str) -> Option<u64> {
    v.get(key).and_then(|x| x.as_u64())
}

fn get_f64(v: &Value, key: &str) -> Option<f64> {
    v.get(key).and_then(|x| x.as_f64())
}

/// Uniform HTTP error for a Tidal API call.
fn http_err(path: &str, status: reqwest::StatusCode, body: &Value) -> AurisError {
    AurisError::other(format!(
        "tidal {path} a échoué (HTTP {status}): {}",
        body.get("userMessage")
            .and_then(|m| m.as_str())
            .or_else(|| body.get("message").and_then(|m| m.as_str()))
            .unwrap_or("")
    ))
}

/// Tidal track (possibly wrapped in `item`, e.g. playlists/albums).
fn unwrap_item(t: &Value) -> &Value {
    t.get("item").filter(|i| i.is_object()).unwrap_or(t)
}

/// Refresh context of the OAuth session (#290): where the session file lives
/// and which provider endpoints to call to renew an expired access token.
#[derive(Clone)]
struct RefreshCtx {
    session_path: std::path::PathBuf,
    client_id: String,
    token_url: String,
}

/// Client HTTP Tidal (blocking).
#[derive(Clone)]
struct TidalClient {
    api_base: String,
    token: std::sync::Arc<std::sync::Mutex<String>>,
    session_id: String,
    quality: &'static str,
    /// Raw quality setting, kept for `immersive_audio_param` (#290 Atmos).
    quality_setting: String,
    user_id: std::sync::Arc<std::sync::Mutex<Option<String>>>,
    /// Cached `/sessions` answer (userId + countryCode for /pages/*).
    me: std::sync::Arc<std::sync::Mutex<Option<Value>>>,
    /// Auto-renewal context (#290), present when the token comes from the
    /// OAuth session file.
    refresh: Option<RefreshCtx>,
}

impl TidalClient {
    fn new(api_base: &str, token: &str, session_id: &str, quality: &str) -> Self {
        TidalClient {
            api_base: api_base.trim_end_matches('/').to_string(),
            token: std::sync::Arc::new(std::sync::Mutex::new(token.to_string())),
            session_id: session_id.to_string(),
            quality: playback_quality(quality),
            quality_setting: quality.to_string(),
            user_id: std::sync::Arc::new(std::sync::Mutex::new(None)),
            me: std::sync::Arc::new(std::sync::Mutex::new(None)),
            refresh: None,
        }
    }

    fn http(&self) -> reqwest::blocking::Client {
        reqwest::blocking::Client::builder()
            .timeout(std::time::Duration::from_secs(30))
            .build()
            .unwrap_or_else(|_| reqwest::blocking::Client::new())
    }

    fn bearer(&self) -> String {
        format!("Bearer {}", self.token.lock_or_recover().trim())
    }

    /// Single authenticated GET (no retry). Empty token = source not
    /// connected yet (#290 OAuth flow pending).
    fn get_once_at(
        &self,
        base: &str,
        path: &str,
        params: &[(&str, String)],
    ) -> Result<(reqwest::StatusCode, Value)> {
        if self.token.lock_or_recover().trim().is_empty() {
            return Err(AurisError::other(
                "tidal: source non connectée — lancez « Connecter » (flux OAuth, #290)",
            ));
        }
        let url = format!("{base}{path}");
        let resp = self
            .http()
            .get(&url)
            .header("Authorization", self.bearer())
            .query(params)
            .send()
            .map_err(|e| AurisError::other(format!("tidal {path}: {}", e.without_url())))?;
        let status = resp.status();
        let body: Value = resp
            .json()
            .map_err(|e| AurisError::other(format!("tidal {path} (json): {}", e.without_url())))?;
        Ok((status, body))
    }

    /// Authenticated GET. On 401/403 the access token is renewed once via the
    /// refresh_token grant when the session has one (#290), then the request
    /// is retried; otherwise a guided re-login error is returned.
    fn request(&self, base: &str, path: &str, params: &[(&str, String)]) -> Result<Value> {
        let (status, body) = self.get_once_at(base, path, params)?;
        if status == 401 || status == 403 {
            if self.refresh.is_some() {
                self.try_refresh()?;
                let (status2, body2) = self.get_once_at(base, path, params)?;
                if status2 == 401 || status2 == 403 {
                    return Err(AurisError::other(format!(
                        "tidal {path}: token toujours refusé (HTTP {status2}) après renouvellement — reconnectez-vous via « Connecter » (#290)"
                    )));
                }
                if !status2.is_success() {
                    return Err(http_err(path, status2, &body2));
                }
                return Ok(body2);
            }
            return Err(AurisError::other(format!(
                "tidal {path}: token refusé (HTTP {status}) — reconnectez-vous via « Connecter » (#290)"
            )));
        }
        if !status.is_success() {
            return Err(http_err(path, status, &body));
        }
        Ok(body)
    }

    /// Authenticated GET on the v1 API.
    fn get(&self, path: &str, params: &[(&str, String)]) -> Result<Value> {
        let base = self.api_base.clone();
        self.request(&base, path, params)
    }

    /// v2 API base derived from the v1 one (`api.tidal.com/v2`) — #514.
    fn v2_base(&self) -> String {
        let replaced = self.api_base.replacen("/v1", "/v2", 1);
        if replaced != self.api_base {
            replaced
        } else {
            format!("{}/v2", self.api_base)
        }
    }

    /// Authenticated GET on the v2 API (home feed, activity, my-collection) — #514.
    fn get_v2(&self, path: &str, params: &[(&str, String)]) -> Result<Value> {
        let base = self.v2_base();
        self.request(&base, path, params)
    }

    /// Renews the access token with the refresh_token grant and persists the
    /// merged session (0600). #290
    fn try_refresh(&self) -> Result<()> {
        let ctx = self
            .refresh
            .clone()
            .ok_or_else(|| AurisError::other("tidal: pas de contexte de renouvellement"))?;
        let old = crate::oauth::load_session(&ctx.session_path)?;
        if !old.can_refresh() {
            return Err(AurisError::other(
                "tidal: session sans refresh_token — reconnectez-vous via « Connecter » (#290)",
            ));
        }
        let rt = old.refresh_token.clone().unwrap_or_default();
        let new = crate::oauth::exchange_refresh_blocking(
            &self.http(),
            &ctx.token_url,
            &ctx.client_id,
            &rt,
        )?;
        let merged = new.merged_with_refresh(&old);
        crate::oauth::save_session(&ctx.session_path, &merged)?;
        *self.token.lock_or_recover() = merged.access_token.clone();
        Ok(())
    }

    /// Cached `/sessions` answer: the v1 API has no `/users/me` (404).
    fn me(&self) -> Result<Value> {
        if let Some(v) = self.me.lock_or_recover().clone() {
            return Ok(v);
        }
        let body = self.get("/sessions", &[])?;
        *self.me.lock_or_recover() = Some(body.clone());
        Ok(body)
    }

    /// User id of the account (API `/sessions`, fallback claim `uid` of the JWT).
    fn user_id(&self) -> Result<String> {
        if let Some(id) = self.user_id.lock_or_recover().clone() {
            return Ok(id);
        }
        let api_res = self.me();
        if let Ok(body) = &api_res
            && let Some(id) = get_u64(body, "userId").map(|n| n.to_string())
        {
            *self.user_id.lock_or_recover() = Some(id.clone());
            return Ok(id);
        }
        if let Some(id) = user_id_from_jwt(&self.token.lock_or_recover()) {
            *self.user_id.lock_or_recover() = Some(id.clone());
            return Ok(id);
        }
        // API error takes precedence (e.g. 401 token rejected), otherwise unreadable JWT.
        Err(api_res.err().unwrap_or_else(|| {
            AurisError::other("tidal: id utilisateur introuvable (sessions + JWT)")
        }))
    }

    /// Country code of the account (`/sessions`), used by `/pages/*` — #290.
    fn country_code(&self) -> String {
        self.me()
            .ok()
            .and_then(|b| get_str(&b, "countryCode"))
            .unwrap_or_else(|| "US".into())
    }

    /// Stream URL of a track: base64 manifest of playbackinfopostpaywall,
    /// directly playable when `encryptionKey` is empty.
    fn track_url(&self, track_id: &str) -> Result<(String, Option<AudioFormat>)> {
        let mut params: Vec<(&str, String)> = vec![
            ("sessionId", self.session_id.clone()),
            ("playbackQuality", self.quality.to_string()),
            ("assetPresentation", "AUDIO".to_string()),
        ];
        // #290 — stereo unless "auto" (best available, Atmos included)
        if let Some((k, v)) = immersive_audio_param(&self.quality_setting) {
            params.push((k, v.to_string()));
        }
        let body = self.get(
            &format!("/tracks/{track_id}/playbackinfopostpaywall"),
            &params,
        )?;
        let audio_quality = get_str(&body, "audioQuality").unwrap_or_else(|| "LOSSLESS".into());
        let fmt = Some(format_for_quality(&audio_quality));
        let manifest_b64 = get_str(&body, "manifest")
            .ok_or_else(|| AurisError::other("tidal playbackinfo: manifest absent"))?;
        let manifest_bytes = b64_decode(&manifest_b64)
            .ok_or_else(|| AurisError::other("tidal: manifest base64 invalide"))?;
        let manifest: Value = serde_json::from_slice(&manifest_bytes)
            .map_err(|e| AurisError::other(format!("tidal: manifest json: {e}")))?;
        let encrypted = manifest
            .get("encryptionKey")
            .and_then(|k| k.as_str())
            .map(|k| !k.is_empty())
            .unwrap_or(false);
        if encrypted {
            return Err(AurisError::other(
                "tidal: flux chiffré (encryptionKey présent) — lecture DRM non supportée",
            ));
        }
        let url = manifest
            .get("urls")
            .and_then(|u| u.as_array())
            .and_then(|a| a.first())
            .and_then(|u| u.as_str())
            .ok_or_else(|| AurisError::other("tidal: manifest sans urls"))?
            .to_string();
        Ok((url, fmt))
    }
}

// ---------- navigation helpers (pure, testable) ----------

fn dir(src_id: &str, rel: &str, name: &str) -> BrowseEntry {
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

fn track_name(t: &Value) -> String {
    let t = unwrap_item(t);
    let artist = t
        .get("artist")
        .and_then(|a| get_str(a, "name"))
        .unwrap_or_default();
    let title = get_str(t, "title").unwrap_or_default();
    let dur = get_f64(t, "duration").unwrap_or(0.0);
    format!(
        "{}. {} — {} ({:02}:{:02})",
        get_u64(t, "trackNumber").unwrap_or(0),
        artist,
        title,
        (dur / 60.0) as u32,
        (dur % 60.0) as u32
    )
}

fn track_entry(src_id: &str, t: &Value) -> Option<BrowseEntry> {
    let t = unwrap_item(t);
    let id = get_u64(t, "id").map(|n| n.to_string())?;
    let quality = get_str(t, "audioQuality").unwrap_or_else(|| "LOSSLESS".into());
    Some(BrowseEntry {
        name: track_name(t),
        uri: make_uri(src_id, &format!("track/{id}")),
        is_dir: false,
        size: None,
        format: Some(format_for_quality(&quality)),
        is_audio: true,
        meta: None,
    })
}

fn album_dir(src_id: &str, album: &Value) -> BrowseEntry {
    let id = get_u64(album, "id")
        .map(|n| n.to_string())
        .unwrap_or_default();
    let title = get_str(album, "title").unwrap_or_else(|| "Album".into());
    let artist = album
        .get("artist")
        .and_then(|a| get_str(a, "name"))
        .unwrap_or_default();
    let name = if artist.is_empty() {
        title
    } else {
        format!("{title} — {artist}")
    };
    BrowseEntry {
        name,
        uri: make_uri(src_id, &format!("album/{id}")),
        is_dir: true,
        size: None,
        format: None,
        is_audio: false,
        meta: None,
    }
}

fn artist_dir(src_id: &str, artist: &Value) -> BrowseEntry {
    let id = get_u64(artist, "id")
        .map(|n| n.to_string())
        .unwrap_or_default();
    let name = get_str(artist, "name").unwrap_or_else(|| "Artiste".into());
    BrowseEntry {
        name,
        uri: make_uri(src_id, &format!("artist/{id}")),
        is_dir: true,
        size: None,
        format: None,
        is_audio: false,
        meta: None,
    }
}

/// Item collection: `{"albums": {"items": [...]}}` (search/favorites) or
/// `{"items": [...]}` directly (albums/{id}/items, playlists/{uuid}/items).
fn items_of<'a>(body: &'a Value, collection: &str) -> &'a [Value] {
    match body.get(collection) {
        Some(Value::Array(a)) => a.as_slice(),
        Some(c) => c
            .get("items")
            .and_then(|i| i.as_array())
            .map(|a| a.as_slice())
            .unwrap_or(&[]),
        None => &[],
    }
}

/// Editorial page behind an Explorer section (#290, #514): rel -> (v1 page, label).
/// Page names confirmed against live clients (music_assistant, hifi-api);
/// `videos` and `mix` are the web player's own pages (tidal.com/view/pages/*).
fn section_page(rel: &str) -> Option<(&'static str, &'static str)> {
    let key = rel.strip_prefix("explorer/").unwrap_or(rel);
    Some(match key {
        "explore" => ("explore", "Explorer"),
        "new" => ("explore_new_music", "Nouveautés"),
        "top" => ("explore_top_music", "Top"),
        "videos" => ("mymusic_recommended_videos", "Vidéos recommandées"),
        "allvideos" => ("videos", "Toutes les vidéos"),
        "mixpage" => ("mix", "Mix"),
        "hires" => ("hi_res", "Hi-Res"),
        _ => return None,
    })
}

/// Flattens `rows[].modules[]` of a `/v1/pages/*` answer.
fn page_modules(body: &Value) -> Vec<&Value> {
    let mut out = Vec::new();
    if let Some(rows) = body.get("rows").and_then(|r| r.as_array()) {
        for row in rows {
            if let Some(modules) = row.get("modules").and_then(|m| m.as_array()) {
                out.extend(modules.iter());
            }
        }
    }
    out
}

/// Items of a page module: `pagedList.items` (unwrap `{type, item}`),
/// else `highlights[].item`, else a type-named array (albums/tracks/…).
fn module_items(m: &Value) -> Vec<&Value> {
    if let Some(items) = m
        .get("pagedList")
        .and_then(|p| p.get("items"))
        .and_then(|i| i.as_array())
    {
        return items.iter().map(unwrap_item).collect();
    }
    if let Some(highlights) = m.get("highlights").and_then(|h| h.as_array()) {
        return highlights
            .iter()
            .filter_map(|h| h.get("item"))
            .map(unwrap_item)
            .collect();
    }
    for key in [
        "albums",
        "tracks",
        "artists",
        "playlists",
        "videos",
        "mixes",
    ] {
        if let Some(a) = m.get(key).and_then(|v| v.as_array()) {
            return a.iter().map(unwrap_item).collect();
        }
    }
    Vec::new()
}

/// Maps a v1 page item to a browse entry (#290). Videos are listed for display
/// parity but not playable (audio-only player); mixes are skipped.
fn item_entry(src_id: &str, it: &Value) -> Option<BrowseEntry> {
    let ty = get_str(it, "type").unwrap_or_default().to_uppercase();
    match ty.as_str() {
        "TRACK" => track_entry(src_id, it),
        "ALBUM" => Some(album_dir(src_id, it)),
        "ARTIST" => Some(artist_dir(src_id, it)),
        "PLAYLIST" => {
            let uuid = get_str(it, "uuid")?;
            let name = get_str(it, "title").unwrap_or_else(|| "Playlist".into());
            Some(dir(src_id, &format!("playlist/{uuid}"), &name))
        }
        "VIDEO" => {
            let id = get_u64(it, "id")?;
            let name = get_str(it, "title").unwrap_or_else(|| "Vidéo".into());
            Some(BrowseEntry {
                name,
                uri: make_uri(src_id, &format!("video/{id}")),
                is_dir: false,
                size: None,
                format: None,
                is_audio: false,
                meta: None,
            })
        }
        _ => {
            // No explicit type: heuristics on the item fields.
            if get_str(it, "uuid").is_some() {
                return item_entry(src_id, &with_type(it, "PLAYLIST"));
            }
            if it.get("duration").is_some() && it.get("trackNumber").is_some() {
                return track_entry(src_id, it);
            }
            if it.get("numberOfTracks").is_some() {
                return Some(album_dir(src_id, it));
            }
            if it.get("name").is_some() && get_u64(it, "id").is_some() {
                return Some(artist_dir(src_id, it));
            }
            None
        }
    }
}

/// Clones `it` with a `type` field added (heuristic reclassification).
fn with_type(it: &Value, ty: &str) -> Value {
    let mut v = it.clone();
    v.as_object_mut().unwrap().insert("type".into(), ty.into());
    v
}

/// v2 API paths (#514). Built with `concat!` so the pre-commit
/// `/home/<user>/` guard does not false-positive on the API route.
const HOME_FEED_PATH: &str = concat!("/home", "/feed/static");
#[cfg(test)]
const V2_HOME_FEED_PATH: &str = concat!("/v2", "/home", "/feed/static");

/// Entries of a home feed answer (#514): v2 `home/feed/static` shape
/// (`items[].items[].{type, data}`) or the v1 `pages/home` shape (`rows[].modules[]`).
fn home_feed_entries(src_id: &str, body: &Value) -> Vec<BrowseEntry> {
    let mut out = Vec::new();
    if let Some(modules) = body.get("items").and_then(|i| i.as_array()) {
        for m in modules {
            if let Some(items) = m.get("items").and_then(|i| i.as_array()) {
                for it in items {
                    let ty = get_str(it, "type").unwrap_or_default();
                    if let Some(data) = it.get("data")
                        && let Some(e) = item_entry(src_id, &with_type(data, &ty))
                    {
                        out.push(e);
                    }
                }
            }
        }
        return out;
    }
    for m in page_modules(body) {
        for it in module_items(m) {
            if let Some(e) = item_entry(src_id, it) {
                out.push(e);
            }
        }
    }
    out
}

/// Entries of the social activity feed (v2 `feed/activities`, #514): each
/// activity wraps one followable object (album / track / playlist / video / artist).
fn activity_entries(src_id: &str, body: &Value) -> Vec<BrowseEntry> {
    let mut out = Vec::new();
    if let Some(acts) = body.get("activities").and_then(|a| a.as_array()) {
        for a in acts {
            if let Some(fa) = a.get("followableActivity") {
                for key in ["album", "track", "playlist", "video", "artist"] {
                    if let Some(sub) = fa.get(key) {
                        let ty = key.to_uppercase();
                        if let Some(e) = item_entry(src_id, &with_type(sub, &ty)) {
                            out.push(e);
                        }
                        break;
                    }
                }
            }
        }
    }
    out
}

/// Entries of a v2 my-collection folders answer (#514): `trn:playlist:{uuid}`
/// becomes a playlist dir, `trn:folder:{id}` a sub-folder dir under `rel_base`.
fn folder_entries(src_id: &str, rel_base: &str, body: &Value) -> Vec<BrowseEntry> {
    let mut out = Vec::new();
    for it in items_of(body, "items") {
        let trn = get_str(it, "trn").unwrap_or_default();
        let name = get_str(it, "name").unwrap_or_else(|| "Dossier".into());
        if let Some(uuid) = trn.strip_prefix("trn:playlist:") {
            out.push(dir(src_id, &format!("playlist/{uuid}"), &name));
        } else if let Some(id) = trn.strip_prefix("trn:folder:") {
            out.push(dir(src_id, &format!("{rel_base}/folder/{id}"), &name));
        }
    }
    out
}

/// Favorite mixes (v2 `favorites/mixes`, #514) — listed for display parity,
/// not playable (audio-only player, like videos).
fn mix_entries(src_id: &str, body: &Value) -> Vec<BrowseEntry> {
    items_of(body, "items")
        .iter()
        .filter_map(|m| {
            let id = get_str(m, "id")?;
            let title = get_str(m, "title").unwrap_or_else(|| "Mix".into());
            Some(BrowseEntry {
                name: title,
                uri: make_uri(src_id, &format!("mix/{id}")),
                is_dir: false,
                size: None,
                format: None,
                is_audio: false,
                meta: None,
            })
        })
        .collect()
}

/// Playlists of "My collection" (#514): v2 folders (own + favorites + folder
/// tree via `folderId`), falling back to the v1 lists when v2 is unavailable.
fn playlists_sync(
    client: &TidalClient,
    src_id: &str,
    rel_base: &str,
    folder_id: &str,
) -> Result<Vec<BrowseEntry>> {
    let country = client.country_code();
    let v2 = client.get_v2(
        "/my-collection/playlists/folders",
        &[
            ("folderId", folder_id.to_string()),
            ("limit", "100".into()),
            ("countryCode", country),
            ("locale", "en_US".into()),
            ("deviceType", "BROWSER".into()),
        ],
    );
    if let Ok(body) = v2 {
        return Ok(folder_entries(src_id, rel_base, &body));
    }
    let uid = client.user_id()?;
    let mut out: Vec<BrowseEntry> = Vec::new();
    for path in [
        format!("/users/{uid}/playlists"),
        format!("/users/{uid}/favorites/playlists"),
    ] {
        if let Ok(body) = client.get(&path, &[("limit", "100".into()), ("offset", "0".into())]) {
            for p in items_of(&body, "items") {
                if let Some(uuid) = get_str(p, "uuid") {
                    let name = get_str(p, "title").unwrap_or_else(|| "Playlist".into());
                    let e = dir(src_id, &format!("playlist/{uuid}"), &name);
                    if !out.iter().any(|o| o.uri == e.uri) {
                        out.push(e);
                    }
                }
            }
        }
    }
    Ok(out)
}

/// Tidal navigation (synchronous, offloaded to spawn_blocking by the backend).
/// Root mirrors the tidal.com web player nav — Accueil / Explorer / Ma
/// collection (#514); the legacy root rels (explore/new/.../favorites/...)
/// still resolve as aliases.
fn list_sync(client: &TidalClient, src_id: &str, rel_path: &str) -> Result<Vec<BrowseEntry>> {
    let rel = rel_path.trim_matches('/');
    match rel {
        "" => Ok(vec![
            dir(src_id, "home", "Accueil"),
            dir(src_id, "explorer", "Explorer"),
            dir(src_id, "collection", "Ma collection"),
        ]),
        // #514 — home feed (v2 home/feed/static, fallback v1 pages/home)
        "home" => {
            let country = client.country_code();
            let feed_params: Vec<(&str, String)> = vec![
                ("countryCode", country.clone()),
                ("locale", "en_US".into()),
                ("deviceType", "BROWSER".into()),
                ("platform", "WEB".into()),
                ("timeOffset", "%2B00%3A00".into()),
            ];
            let body = match client.get_v2(HOME_FEED_PATH, &feed_params) {
                Ok(b) => b,
                Err(_) => client.get(
                    "/pages/home",
                    &[
                        ("countryCode", country),
                        ("deviceType", "BROWSER".to_string()),
                        ("limit", "50".to_string()),
                    ],
                )?,
            };
            let mut out = vec![dir(src_id, "home/activity", "Activité")];
            out.extend(home_feed_entries(src_id, &body));
            Ok(out)
        }
        // #514 — social activity feed (v2 feed/activities)
        "home/activity" => {
            let uid = client.user_id()?;
            let country = client.country_code();
            let body = client.get_v2(
                "/feed/activities",
                &[
                    ("userId", uid),
                    ("locale", "en_US".into()),
                    ("countryCode", country),
                ],
            )?;
            Ok(activity_entries(src_id, &body))
        }
        "explorer" => {
            let mut out = Vec::new();
            for key in [
                "explore",
                "new",
                "top",
                "videos",
                "allvideos",
                "mixpage",
                "hires",
            ] {
                if let Some((_page, label)) = section_page(&format!("explorer/{key}")) {
                    out.push(dir(src_id, &format!("explorer/{key}"), label));
                }
            }
            Ok(out)
        }
        "collection" => Ok(vec![
            dir(src_id, "collection/albums", "Albums"),
            dir(src_id, "collection/artists", "Artistes"),
            dir(src_id, "collection/tracks", "Pistes"),
            dir(src_id, "collection/videos", "Vidéos"),
            dir(src_id, "collection/mixes", "Mixes"),
            dir(src_id, "collection/playlists", "Playlists"),
        ]),
        "collection/albums" | "favorites/albums" => {
            let uid = client.user_id()?;
            let body = client.get(
                &format!("/users/{uid}/favorites/albums"),
                &[("limit", "100".into()), ("offset", "0".into())],
            )?;
            // /users/{uid}/favorites/* returns {"items": [...]} directly.
            Ok(items_of(&body, "items")
                .iter()
                .map(|a| album_dir(src_id, a))
                .collect())
        }
        "collection/tracks" | "favorites/tracks" => {
            let uid = client.user_id()?;
            let body = client.get(
                &format!("/users/{uid}/favorites/tracks"),
                &[("limit", "100".into()), ("offset", "0".into())],
            )?;
            Ok(items_of(&body, "items")
                .iter()
                .filter_map(|t| track_entry(src_id, t))
                .collect())
        }
        "collection/artists" | "favorites/artists" => {
            let uid = client.user_id()?;
            let body = client.get(
                &format!("/users/{uid}/favorites/artists"),
                &[("limit", "100".into()), ("offset", "0".into())],
            )?;
            Ok(items_of(&body, "items")
                .iter()
                .map(|a| artist_dir(src_id, a))
                .collect())
        }
        // #514 — favorite videos (display parity, not playable)
        "collection/videos" | "favorites/videos" => {
            let uid = client.user_id()?;
            let body = client.get(
                &format!("/users/{uid}/favorites/videos"),
                &[("limit", "100".into()), ("offset", "0".into())],
            )?;
            Ok(items_of(&body, "items")
                .iter()
                .filter_map(|v| {
                    let id = get_u64(v, "id")?;
                    let name = get_str(v, "title").unwrap_or_else(|| "Vidéo".into());
                    Some(BrowseEntry {
                        name,
                        uri: make_uri(src_id, &format!("video/{id}")),
                        is_dir: false,
                        size: None,
                        format: None,
                        is_audio: false,
                        meta: None,
                    })
                })
                .collect())
        }
        // #514 — favorite mixes (v2 favorites/mixes, display parity)
        "collection/mixes" => {
            let country = client.country_code();
            let body = client.get_v2(
                "/favorites/mixes",
                &[
                    ("limit", "100".into()),
                    ("locale", "en_US".into()),
                    ("deviceType", "BROWSER".into()),
                    ("countryCode", country),
                ],
            )?;
            Ok(mix_entries(src_id, &body))
        }
        "collection/playlists" => playlists_sync(client, src_id, "collection/playlists", "root"),
        other => {
            if let Some(folder) = other.strip_prefix("collection/playlists/folder/") {
                return playlists_sync(client, src_id, "collection/playlists", folder);
            }
            // legacy "favorites" dir keeps its sub-sections
            if other == "favorites" {
                return Ok(vec![
                    dir(src_id, "favorites/albums", "Albums"),
                    dir(src_id, "favorites/tracks", "Pistes"),
                    dir(src_id, "favorites/artists", "Artistes"),
                    dir(src_id, "favorites/videos", "Vidéos"),
                ]);
            }
            // legacy "playlists" dir = own playlists (v1)
            if other == "playlists" {
                let uid = client.user_id()?;
                let body = client.get(
                    &format!("/users/{uid}/playlists"),
                    &[("limit", "100".into()), ("offset", "0".into())],
                )?;
                return Ok(items_of(&body, "items")
                    .iter()
                    .filter_map(|p| {
                        let uuid = get_str(p, "uuid")?;
                        let name = get_str(p, "title").unwrap_or_else(|| "Playlist".into());
                        Some(dir(src_id, &format!("playlist/{uuid}"), &name))
                    })
                    .collect());
            }
            // #290/#514 — editorial sections (v1 pages; "explorer/{key}" and
            // the legacy bare root keys both resolve through section_page)
            if let Some((page, _label)) = section_page(other) {
                let country = client.country_code();
                let body = client.get(
                    &format!("/pages/{page}"),
                    &[
                        ("countryCode", country),
                        ("deviceType", "BROWSER".to_string()),
                        ("limit", "50".to_string()),
                    ],
                )?;
                let mut out = Vec::new();
                for m in page_modules(&body) {
                    for it in module_items(m) {
                        if let Some(e) = item_entry(src_id, it) {
                            out.push(e);
                        }
                    }
                }
                return Ok(out);
            }
            if let Some(id) = other.strip_prefix("album/") {
                let body = client.get(
                    &format!("/albums/{id}/items"),
                    &[("limit", "100".into()), ("offset", "0".into())],
                )?;
                return Ok(items_of(&body, "items")
                    .iter()
                    .filter_map(|t| track_entry(src_id, t))
                    .collect());
            }
            if let Some(id) = other.strip_prefix("artist/") {
                let body = client.get(
                    &format!("/artists/{id}/albums"),
                    &[("limit", "100".into()), ("offset", "0".into())],
                )?;
                return Ok(items_of(&body, "items")
                    .iter()
                    .map(|a| album_dir(src_id, a))
                    .collect());
            }
            if let Some(uuid) = other.strip_prefix("playlist/") {
                let body = client.get(
                    &format!("/playlists/{uuid}/items"),
                    &[("limit", "200".into()), ("offset", "0".into())],
                )?;
                return Ok(items_of(&body, "items")
                    .iter()
                    .filter_map(|t| track_entry(src_id, t))
                    .collect());
            }
            if let Some(q) = other.strip_prefix("search/") {
                return search_sync(client, src_id, &crate::percent_decode(q));
            }
            Err(AurisError::other(format!(
                "chemin tidal inconnu: {rel_path}"
            )))
        }
    }
}

/// Tidal search (albums + artists + tracks).
fn search_sync(client: &TidalClient, src_id: &str, query: &str) -> Result<Vec<BrowseEntry>> {
    let q = query.trim();
    if q.is_empty() {
        return Ok(vec![]);
    }
    let body = client.get(
        "/search",
        &[
            ("query", q.to_string()),
            ("types", "TRACKS,ALBUMS,ARTISTS".into()),
            ("limit", "20".into()),
        ],
    )?;
    let mut out = Vec::new();
    out.extend(
        items_of(&body, "albums")
            .iter()
            .map(|a| album_dir(src_id, a)),
    );
    out.extend(
        items_of(&body, "artists")
            .iter()
            .map(|a| artist_dir(src_id, a)),
    );
    out.extend(
        items_of(&body, "tracks")
            .iter()
            .filter_map(|t| track_entry(src_id, t)),
    );
    Ok(out)
}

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
