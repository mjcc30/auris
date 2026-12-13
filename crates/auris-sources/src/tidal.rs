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
use auris_core::{AudioFormat, AurisError, BrowseEntry, Result, Source, SourceKind};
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
/// for tracks that have one. Only « auto » (la plus haute possible) keeps
/// Atmos when available — #290.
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
        },
        "LOSSLESS" => AudioFormat::Pcm {
            sample_rate: 44100,
            bits: 16,
            channels: 2,
        },
        // HI_RES / HI_RES_LOSSLESS: FLAC 24-bit up to 192 kHz (MQA included).
        _ => AudioFormat::Pcm {
            sample_rate: 192000,
            bits: 24,
            channels: 2,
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

/// Extracts the user id from a Tidal session JWT (payload, claim `userId`
/// or `user.id`) — fallback if `/users/me` does not answer.
fn user_id_from_jwt(token: &str) -> Option<String> {
    let payload = token.split('.').nth(1)?;
    let bytes = b64_decode(payload)?;
    let v: Value = serde_json::from_slice(&bytes).ok()?;
    v.get("userId")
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
    /// Cached `/users/me` answer (user id + countryCode for /pages/*).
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
        format!("Bearer {}", self.token.lock().unwrap().trim())
    }

    /// Single authenticated GET (no retry). Empty token = source not
    /// connected yet (#290 OAuth flow pending).
    fn get_once(
        &self,
        path: &str,
        params: &[(&str, String)],
    ) -> Result<(reqwest::StatusCode, Value)> {
        if self.token.lock().unwrap().trim().is_empty() {
            return Err(AurisError::other(
                "tidal: source non connectée — lancez « Connecter » (flux OAuth, #290)",
            ));
        }
        let url = format!("{}{}", self.api_base, path);
        let resp = self
            .http()
            .get(&url)
            .header("Authorization", self.bearer())
            .query(params)
            .send()
            .map_err(|e| AurisError::other(format!("tidal {path}: {e}")))?;
        let status = resp.status();
        let body: Value = resp
            .json()
            .map_err(|e| AurisError::other(format!("tidal {path} (json): {e}")))?;
        Ok((status, body))
    }

    /// Authenticated GET. On 401/403 the access token is renewed once via the
    /// refresh_token grant when the session has one (#290), then the request
    /// is retried; otherwise a guided re-login error is returned.
    fn get(&self, path: &str, params: &[(&str, String)]) -> Result<Value> {
        let (status, body) = self.get_once(path, params)?;
        if status == 401 || status == 403 {
            if self.refresh.is_some() {
                self.try_refresh()?;
                let (status2, body2) = self.get_once(path, params)?;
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
        *self.token.lock().unwrap() = merged.access_token.clone();
        Ok(())
    }

    /// Cached `/users/me` answer.
    fn me(&self) -> Result<Value> {
        if let Some(v) = self.me.lock().unwrap().clone() {
            return Ok(v);
        }
        let body = self.get("/users/me", &[])?;
        *self.me.lock().unwrap() = Some(body.clone());
        Ok(body)
    }

    /// User id of the account (API `/users/me`, fallback claim `userId` of the JWT).
    fn user_id(&self) -> Result<String> {
        if let Some(id) = self.user_id.lock().unwrap().clone() {
            return Ok(id);
        }
        let api_res = self.me();
        if let Ok(body) = &api_res
            && let Some(id) = get_u64(body, "id").map(|n| n.to_string())
        {
            *self.user_id.lock().unwrap() = Some(id.clone());
            return Ok(id);
        }
        if let Some(id) = user_id_from_jwt(&self.token.lock().unwrap()) {
            *self.user_id.lock().unwrap() = Some(id.clone());
            return Ok(id);
        }
        // API error takes precedence (e.g. 401 token rejected), otherwise unreadable JWT.
        Err(api_res.err().unwrap_or_else(|| {
            AurisError::other("tidal: id utilisateur introuvable (users/me + JWT)")
        }))
    }

    /// Country code of the account (`/users/me`), used by `/pages/*` — #290.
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
        // #290 — stéréo sauf « auto » (la plus haute possible, Atmos inclus)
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

/// Editorial page behind a root section (#290): (rel path) -> (v1 page, label).
/// Page names confirmed against live clients (music_assistant, hifi-api):
/// pages/explore, explore_new_music, explore_top_music, hi_res,
/// mymusic_recommended_videos.
fn section_page(rel: &str) -> Option<(&'static str, &'static str)> {
    Some(match rel {
        "explore" => ("explore", "Explorer"),
        "new" => ("explore_new_music", "Nouveautés"),
        "top" => ("explore_top_music", "Top"),
        "videos" => ("mymusic_recommended_videos", "Vidéos"),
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

/// Tidal navigation (synchronous, offloaded to spawn_blocking by the backend).
fn list_sync(client: &TidalClient, src_id: &str, rel_path: &str) -> Result<Vec<BrowseEntry>> {
    let rel = rel_path.trim_matches('/');
    match rel {
        "" => Ok(vec![
            dir(src_id, "explore", "Explorer"),
            dir(src_id, "new", "Nouveautés"),
            dir(src_id, "top", "Top"),
            dir(src_id, "videos", "Vidéos"),
            dir(src_id, "hires", "Hi-Res"),
            dir(src_id, "favorites", "Favoris"),
            dir(src_id, "playlists", "Mes playlists"),
        ]),
        "favorites" => Ok(vec![
            dir(src_id, "favorites/albums", "Albums"),
            dir(src_id, "favorites/tracks", "Pistes"),
            dir(src_id, "favorites/artists", "Artistes"),
        ]),
        "favorites/albums" => {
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
        "favorites/tracks" => {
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
        "favorites/artists" => {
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
        "playlists" => {
            let uid = client.user_id()?;
            let body = client.get(
                &format!("/users/{uid}/playlists"),
                &[("limit", "100".into()), ("offset", "0".into())],
            )?;
            // /users/{uid}/playlists returns {"items": [...]} directly.
            Ok(items_of(&body, "items")
                .iter()
                .filter_map(|p| {
                    let uuid = get_str(p, "uuid")?;
                    let name = get_str(p, "title").unwrap_or_else(|| "Playlist".into());
                    Some(dir(src_id, &format!("playlist/{uuid}"), &name))
                })
                .collect())
        }
        other => {
            // #290 — sections éditoriales (pages v1 : explore, nouveautés, top, vidéos, hi-res)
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
                    .unwrap_or_else(|| crate::oauth::DEFAULT_TIDAL_CLIENT_ID.to_string()),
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
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn client() -> TidalClient {
        TidalClient::new("http://localhost", "tok", "SID", "hires")
    }

    #[test]
    fn b64_roundtrip() {
        // "hello" in standard and url-safe base64
        assert_eq!(b64_decode("aGVsbG8=").unwrap(), b"hello");
        assert_eq!(b64_decode("aGVsbG8").unwrap(), b"hello");
        assert_eq!(
            b64_decode("eyJ1c2VySWQiOjQyfQ").unwrap(),
            br#"{"userId":42}"#
        );
        assert!(b64_decode("!!!").is_none());
    }

    #[test]
    fn jwt_user_id() {
        // payload {"userId": 4242} in unpadded base64url
        let tok = format!("aaa.{}.ccc", base64url(br#"{"userId": 4242}"#));
        assert_eq!(user_id_from_jwt(&tok).as_deref(), Some("4242"));
        assert!(user_id_from_jwt("pas.un.jwt").is_none());
    }

    fn base64url(data: &[u8]) -> String {
        const A: &[u8] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789-_";
        let mut out = String::new();
        for chunk in data.chunks(3) {
            let b = [
                chunk[0],
                *chunk.get(1).unwrap_or(&0),
                *chunk.get(2).unwrap_or(&0),
            ];
            let n = ((b[0] as u32) << 16) | ((b[1] as u32) << 8) | b[2] as u32;
            out.push(A[(n >> 18) as usize & 63] as char);
            out.push(A[(n >> 12) as usize & 63] as char);
            if chunk.len() > 1 {
                out.push(A[(n >> 6) as usize & 63] as char);
            }
            if chunk.len() > 2 {
                out.push(A[n as usize & 63] as char);
            }
        }
        out
    }

    #[test]
    fn quality_mapping() {
        assert_eq!(playback_quality("hires"), "HI_RES_LOSSLESS");
        assert_eq!(playback_quality("auto"), "HI_RES_LOSSLESS");
        assert_eq!(playback_quality("lossless"), "LOSSLESS");
        assert_eq!(playback_quality("low"), "LOW");
        assert_eq!(playback_quality("high"), "HIGH");
        assert_eq!(playback_quality(""), "LOSSLESS");
        match format_for_quality("LOSSLESS") {
            AudioFormat::Pcm {
                sample_rate, bits, ..
            } => {
                assert_eq!((sample_rate, bits), (44100, 16));
            }
            _ => panic!(),
        }
        match format_for_quality("LOW") {
            AudioFormat::Pcm {
                sample_rate, bits, ..
            } => {
                assert_eq!((sample_rate, bits), (44100, 16));
            }
            _ => panic!(),
        }
    }

    #[test]
    fn parse_album_items_wrapper() {
        // /albums/{id}/items wraps each track in {"item": {...}}
        let body = json!({"items": [
            {"type": "track", "item": {"id": 101, "title": "So What", "trackNumber": 1,
                "duration": 545.0, "artist": {"name": "Miles Davis"}, "audioQuality": "LOSSLESS"}},
            {"id": 102, "title": "Direct", "trackNumber": 2, "duration": 10.0, "audioQuality": "HI_RES"}
        ]});
        let tracks: Vec<_> = items_of(&body, "items")
            .iter()
            .filter_map(|t| track_entry("t1", t))
            .collect();
        assert_eq!(tracks.len(), 2);
        assert!(tracks[0].uri.ends_with("/track/101"));
        assert!(tracks[0].name.contains("Miles Davis"));
        assert!(tracks[0].name.contains("09:05"));
        match tracks[1].format.unwrap() {
            AudioFormat::Pcm {
                sample_rate, bits, ..
            } => assert_eq!((sample_rate, bits), (192000, 24)),
            _ => panic!(),
        }
    }

    #[test]
    fn root_listing_dirs() {
        // #290 — sections éditoriales + favoris + playlists à la racine.
        let entries = list_sync(&client(), "t1", "").unwrap();
        let rels: Vec<&str> = entries.iter().map(|e| e.uri.as_str()).collect();
        for want in [
            "explore",
            "new",
            "top",
            "videos",
            "hires",
            "favorites",
            "playlists",
        ] {
            assert!(
                rels.iter().any(|u| u == &format!("src://t1/{want}")),
                "section manquante: {want} dans {rels:?}"
            );
        }
        assert!(entries.iter().all(|e| e.is_dir));
    }

    #[test]
    fn section_page_mapping() {
        // pages v1 confirmées côté clients tiers (music_assistant, hifi-api) — #290
        assert_eq!(section_page("explore").unwrap().0, "explore");
        assert_eq!(section_page("new").unwrap().0, "explore_new_music");
        assert_eq!(section_page("top").unwrap().0, "explore_top_music");
        assert_eq!(
            section_page("videos").unwrap().0,
            "mymusic_recommended_videos"
        );
        assert_eq!(section_page("hires").unwrap().0, "hi_res");
        assert!(section_page("favorites").is_none());
        assert!(section_page("nimportequoi").is_none());
    }

    #[test]
    fn immersive_audio_param_mapping() {
        // #290 — « auto » (la plus haute possible) laisse passer l'Atmos quand
        // la piste en a un ; les autres qualités demandent le flux stéréo.
        assert_eq!(immersive_audio_param("auto"), None);
        assert_eq!(immersive_audio_param(""), None); // défaut = auto
        assert_eq!(
            immersive_audio_param("lossless"),
            Some(("immersiveaudio", "false"))
        );
        assert_eq!(
            immersive_audio_param("hires"),
            Some(("immersiveaudio", "false"))
        );
        assert_eq!(
            immersive_audio_param("LOW"),
            Some(("immersiveaudio", "false"))
        );
    }

    /// Forme documentée d'une page /v1/pages/* : rows[].modules[], items dans
    /// pagedList.items (wrappés {type, item}), highlights[].item, ou tableau
    /// nommé (albums/tracks/...).
    fn page_fixture() -> Value {
        json!({
            "title": "Top",
            "rows": [
                { "modules": [ { "type": "TRACK_LIST", "title": "Top tracks", "pagedList": { "items": [
                    { "type": "TRACK", "item": { "id": 501, "title": "Song A", "trackNumber": 1, "duration": 200.0, "artist": {"name": "ArtA"}, "audioQuality": "LOSSLESS" } },
                    { "id": 502, "title": "Song B", "trackNumber": 2, "duration": 180.0, "audioQuality": "HI_RES_LOSSLESS" }
                ] } } ] },
                { "modules": [ { "type": "ALBUM_LIST", "title": "Top albums", "pagedList": { "items": [
                    { "type": "ALBUM", "item": { "id": 601, "title": "Album A", "artist": {"name": "ArtA"}, "numberOfTracks": 10 } }
                ] } } ] },
                { "modules": [ { "type": "HIGHLIGHT_MODULE", "highlights": [
                    { "item": { "type": "ARTIST", "id": 701, "name": "Artiste H" } },
                    { "item": { "type": "PLAYLIST", "uuid": "uuid-1", "title": "Mix du vendredi" } }
                ] } ] },
                { "modules": [ { "type": "VIDEO_LIST", "videos": [
                    { "type": "VIDEO", "id": 801, "title": "Clip A", "duration": 210.0 }
                ] } ] }
            ]
        })
    }

    #[test]
    fn page_modules_and_items_parsing() {
        let body = page_fixture();
        let modules = page_modules(&body);
        assert_eq!(modules.len(), 4);
        let n: usize = modules.iter().map(|m| module_items(m).len()).sum();
        assert_eq!(n, 6, "2 tracks + 1 album + 2 highlights + 1 video");
        // pagedList items are unwrapped from {type, item}
        let first_track = module_items(modules[0])[0];
        assert_eq!(get_u64(first_track, "id"), Some(501));
        // named-array module (videos)
        let videos = module_items(modules[3]);
        assert_eq!(videos.len(), 1);
        assert_eq!(get_u64(videos[0], "id"), Some(801));
    }

    #[test]
    fn item_entry_classification() {
        let body = page_fixture();
        let modules = page_modules(&body);
        let entries: Vec<BrowseEntry> = modules
            .iter()
            .flat_map(|m| module_items(m))
            .filter_map(|it| item_entry("t1", it))
            .collect();
        let uris: Vec<&str> = entries.iter().map(|e| e.uri.as_str()).collect();
        assert!(uris.contains(&"src://t1/track/501"), "{uris:?}");
        assert!(uris.contains(&"src://t1/track/502"), "{uris:?}");
        assert!(uris.contains(&"src://t1/album/601"), "{uris:?}");
        assert!(uris.contains(&"src://t1/artist/701"), "{uris:?}");
        assert!(uris.contains(&"src://t1/playlist/uuid-1"), "{uris:?}");
        // vidéo listée mais non lisible (lecteur audio uniquement)
        let vid = entries
            .iter()
            .find(|e| e.uri == "src://t1/video/801")
            .unwrap();
        assert!(!vid.is_audio && !vid.is_dir);
        assert!(vid.name.contains("Clip A"));
        // piste HI_RES_LOSSLESS -> format 24/192
        let t502 = entries
            .iter()
            .find(|e| e.uri == "src://t1/track/502")
            .unwrap();
        match t502.format.unwrap() {
            AudioFormat::Pcm {
                sample_rate, bits, ..
            } => assert_eq!((sample_rate, bits), (192000, 24)),
            _ => panic!(),
        }
    }

    #[test]
    fn item_entry_heuristics_without_type() {
        // items sans champ `type` : heuristiques sur les champs présents
        assert!(
            item_entry("t1", &json!({"id": 1, "uuid": "u", "title": "P"}))
                .unwrap()
                .uri
                .contains("playlist/")
        );
        assert!(
            item_entry(
                "t1",
                &json!({"id": 2, "title": "T", "duration": 10.0, "trackNumber": 1})
            )
            .unwrap()
            .uri
            .contains("track/")
        );
        assert!(
            item_entry("t1", &json!({"id": 3, "title": "A", "numberOfTracks": 5}))
                .unwrap()
                .uri
                .contains("album/")
        );
        assert!(
            item_entry("t1", &json!({"id": 4, "name": "Art"}))
                .unwrap()
                .uri
                .contains("artist/")
        );
        assert!(item_entry("t1", &json!({"foo": "bar"})).is_none());
    }

    /// Petit serveur HTTP std à deux endpoints : l'API renvoie 401 une fois
    /// puis 200, le token endpoint renvoie un nouveau access token (sans
    /// refresh_token -> le merge doit garder l'ancien).
    fn mock_api_with_refresh() -> (String, String, std::path::PathBuf) {
        use std::io::{Read, Write};
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let port = listener.local_addr().unwrap().port();
        let api_hits = std::sync::Arc::new(std::sync::atomic::AtomicUsize::new(0));
        let api_hits2 = api_hits.clone();
        std::thread::spawn(move || {
            for stream in listener.incoming() {
                let mut stream = stream.unwrap();
                let mut buf = vec![0u8; 16384];
                let n = stream.read(&mut buf).unwrap();
                let req = String::from_utf8_lossy(&buf[..n]).to_string();
                let line = req.lines().next().unwrap_or("").to_string();
                let (body, code) = if line.starts_with("POST /token") {
                    assert!(req.contains("grant_type=refresh_token"), "{req}");
                    assert!(req.contains("refresh_token=RT-OLD"), "{req}");
                    (
                        r#"{"access_token":"AT-NEW","token_type":"Bearer","expires_in":3600}"#
                            .to_string(),
                        200,
                    )
                } else if line.starts_with("GET /api/users/me") {
                    let hit = api_hits2.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
                    if hit == 0 {
                        (r#"{"userMessage":"Token expired"}"#.to_string(), 401)
                    } else {
                        (r#"{"id":42,"countryCode":"FR"}"#.to_string(), 200)
                    }
                } else {
                    (r#"{"userMessage":"not found"}"#.to_string(), 404)
                };
                let resp = format!(
                    "HTTP/1.1 {code} X\r\ncontent-type: application/json\r\ncontent-length: {}\r\nconnection: close\r\n\r\n{}",
                    body.len(),
                    body
                );
                stream.write_all(resp.as_bytes()).unwrap();
            }
        });
        // session initiale avec refresh_token
        let dir = std::env::temp_dir().join(format!("auris-tidal-refresh-{}", std::process::id()));
        let path = crate::oauth::session_path(&dir, "t1").unwrap();
        crate::oauth::save_session(
            &path,
            &crate::oauth::OAuthTokens {
                access_token: "AT-OLD".into(),
                refresh_token: Some("RT-OLD".into()),
                token_type: "Bearer".into(),
                expires_in: Some(3600),
                scope: None,
                obtained_at: 1000,
                qobuz_user_auth_token: None,
                qobuz_app_id: None,
                qobuz_app_secret: None,
            },
        )
        .unwrap();
        (
            format!("http://127.0.0.1:{port}/api"),
            format!("http://127.0.0.1:{port}/token"),
            path,
        )
    }

    #[test]
    fn get_retries_once_after_refresh_on_401() {
        let (api_base, token_url, session_file) = mock_api_with_refresh();
        let mut c = client();
        c.api_base = api_base;
        c.token = std::sync::Arc::new(std::sync::Mutex::new("AT-OLD".to_string()));
        c.refresh = Some(RefreshCtx {
            session_path: session_file.clone(),
            client_id: "CID".into(),
            token_url,
        });
        // 1er appel : 401 -> refresh -> retry 200
        let body = c.get("/users/me", &[]).unwrap();
        assert_eq!(get_u64(&body, "id"), Some(42));
        // le token en mémoire a été renouvelé
        assert_eq!(c.token.lock().unwrap().as_str(), "AT-NEW");
        // la session persistée contient le nouveau access token ET l'ancien refresh (merge RFC 6749)
        let saved = crate::oauth::load_session(&session_file).unwrap();
        assert_eq!(saved.access_token, "AT-NEW");
        assert_eq!(saved.refresh_token.as_deref(), Some("RT-OLD"));
        std::fs::remove_dir_all(session_file.parent().unwrap().parent().unwrap()).ok();
    }

    #[test]
    fn get_without_refresh_token_reports_reconnect() {
        use std::io::{Read, Write};
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let port = listener.local_addr().unwrap().port();
        std::thread::spawn(move || {
            for stream in listener.incoming() {
                let mut stream = stream.unwrap();
                let mut buf = vec![0u8; 16384];
                let _ = stream.read(&mut buf).unwrap();
                let body = r#"{"userMessage":"Token expired"}"#;
                let resp = format!(
                    "HTTP/1.1 401 X\r\ncontent-type: application/json\r\ncontent-length: {}\r\nconnection: close\r\n\r\n{}",
                    body.len(),
                    body
                );
                stream.write_all(resp.as_bytes()).unwrap();
            }
        });
        let mut c = client();
        c.api_base = format!("http://127.0.0.1:{port}/api");
        // pas de RefreshCtx -> pas de renouvellement possible
        let err = c.get("/users/me", &[]).unwrap_err();
        let msg = err.to_string();
        assert!(msg.contains("401"), "{msg}");
        assert!(msg.contains("Connecter"), "{msg}");
    }

    #[test]
    fn unknown_path_err() {
        assert!(list_sync(&client(), "t1", "nimportequoi").is_err());
    }

    #[test]
    fn source_kind_serde() {
        let src: Source = serde_json::from_str(
            r#"{"id":"t","name":"Tidal","enabled":true,"kind":"tidal","token":"abc"}"#,
        )
        .unwrap();
        match &src.kind {
            SourceKind::Tidal {
                quality,
                session_id,
                api_base,
                ..
            } => {
                assert_eq!(quality, "lossless");
                assert!(session_id.is_none());
                assert!(api_base.is_none());
            }
            _ => panic!("attendu Tidal"),
        }
        let s = serde_json::to_string(&src).unwrap();
        assert!(s.contains(r#""kind":"tidal""#), "{s}");
    }
}
