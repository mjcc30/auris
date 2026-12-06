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

use crate::{http::HttpSource, make_uri, SeekRead, SourceBackend};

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

/// Tidal track (possibly wrapped in `item`, e.g. playlists/albums).
fn unwrap_item(t: &Value) -> &Value {
    t.get("item").filter(|i| i.is_object()).unwrap_or(t)
}

/// Client HTTP Tidal (blocking).
#[derive(Clone)]
struct TidalClient {
    api_base: String,
    token: String,
    session_id: String,
    quality: &'static str,
    user_id: std::sync::Arc<std::sync::Mutex<Option<String>>>,
}

impl TidalClient {
    fn new(api_base: &str, token: &str, session_id: &str, quality: &str) -> Self {
        TidalClient {
            api_base: api_base.trim_end_matches('/').to_string(),
            token: token.to_string(),
            session_id: session_id.to_string(),
            quality: playback_quality(quality),
            user_id: std::sync::Arc::new(std::sync::Mutex::new(None)),
        }
    }

    fn http(&self) -> reqwest::blocking::Client {
        reqwest::blocking::Client::builder()
            .timeout(std::time::Duration::from_secs(30))
            .build()
            .unwrap_or_else(|_| reqwest::blocking::Client::new())
    }

    /// Authenticated GET; 401 = expired token (no re-login possible here).
    /// Empty token = source not connected yet (#290 OAuth flow pending).
    fn get(&self, path: &str, params: &[(&str, String)]) -> Result<Value> {
        if self.token.trim().is_empty() {
            return Err(AurisError::other(
                "tidal: source non connectée — lancez « Connecter » (flux OAuth, #290)",
            ));
        }
        let url = format!("{}{}", self.api_base, path);
        let resp = self
            .http()
            .get(&url)
            .header("Authorization", format!("Bearer {}", self.token))
            .query(params)
            .send()
            .map_err(|e| AurisError::other(format!("tidal {path}: {e}")))?;
        let status = resp.status();
        let body: Value = resp
            .json()
            .map_err(|e| AurisError::other(format!("tidal {path} (json): {e}")))?;
        if status == 401 || status == 403 {
            return Err(AurisError::other(format!(
                "tidal {path}: token refusé (HTTP {status}) — regénérez le token de session"
            )));
        }
        if !status.is_success() {
            return Err(AurisError::other(format!(
                "tidal {path} a échoué (HTTP {status}): {}",
                body.get("userMessage")
                    .and_then(|m| m.as_str())
                    .or_else(|| body.get("message").and_then(|m| m.as_str()))
                    .unwrap_or("")
            )));
        }
        Ok(body)
    }

    /// User id of the account (API `/users/me`, fallback claim `userId` of the JWT).
    fn user_id(&self) -> Result<String> {
        if let Some(id) = self.user_id.lock().unwrap().clone() {
            return Ok(id);
        }
        let api_res = self.get("/users/me", &[]);
        if let Ok(body) = &api_res {
            if let Some(id) = get_u64(body, "id").map(|n| n.to_string()) {
                *self.user_id.lock().unwrap() = Some(id.clone());
                return Ok(id);
            }
        }
        if let Some(id) = user_id_from_jwt(&self.token) {
            *self.user_id.lock().unwrap() = Some(id.clone());
            return Ok(id);
        }
        // API error takes precedence (e.g. 401 token rejected), otherwise unreadable JWT.
        Err(api_res.err().unwrap_or_else(|| {
            AurisError::other("tidal: id utilisateur introuvable (users/me + JWT)")
        }))
    }

    /// Stream URL of a track: base64 manifest of playbackinfopostpaywall,
    /// directly playable when `encryptionKey` is empty.
    fn track_url(&self, track_id: &str) -> Result<(String, Option<AudioFormat>)> {
        let body = self.get(
            &format!("/tracks/{track_id}/playbackinfopostpaywall"),
            &[
                ("sessionId", self.session_id.clone()),
                ("playbackQuality", self.quality.to_string()),
                ("assetPresentation", "AUDIO".to_string()),
            ],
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

/// Tidal navigation (synchronous, offloaded to spawn_blocking by the backend).
fn list_sync(client: &TidalClient, src_id: &str, rel_path: &str) -> Result<Vec<BrowseEntry>> {
    let rel = rel_path.trim_matches('/');
    match rel {
        "" => Ok(vec![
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
    /// #290) as a token source when the source has no manual token.
    pub fn new_with_data_dir(source: Source, data_dir: Option<&std::path::Path>) -> Result<Self> {
        let (token, session_id, quality, api_base) = match &source.kind {
            SourceKind::Tidal {
                token,
                session_id,
                quality,
                api_base,
                ..
            } => (
                token.clone(),
                session_id.clone(),
                quality.clone(),
                api_base.clone(),
            ),
            _ => return Err(AurisError::other("source non tidal")),
        };
        // Token resolution order (#290): manual token in the config (legacy),
        // then the local OAuth session file. Empty token = degraded mode:
        // the source builds fine, API calls return a clear "not connected" error.
        let token = match token.filter(|t| !t.trim().is_empty()) {
            Some(t) => t,
            None => match data_dir {
                Some(dir) => crate::oauth::session_path(dir, &source.id)
                    .ok()
                    .and_then(|p| crate::oauth::load_session(&p).ok())
                    .map(|s| s.access_token)
                    .unwrap_or_default(),
                None => String::new(),
            },
        };
        let client = TidalClient::new(
            api_base.as_deref().unwrap_or(DEFAULT_API_BASE),
            &token,
            session_id.as_deref().unwrap_or(""),
            &quality,
        );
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
        let entries = list_sync(&client(), "t1", "").unwrap();
        assert_eq!(entries.len(), 2);
        assert!(entries.iter().all(|e| e.is_dir));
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
