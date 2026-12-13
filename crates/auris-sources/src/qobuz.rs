//! Qobuz source (#25) — community API + personal account.
//!
//! Authentification : `POST {base}/user/login` (app_id + user + password)
//! returns a `user_auth_token`; the following calls send the headers
//! `X-App-Id`, `X-App-Secret`, `X-User-Auth-Token`. The app_id/app_secret are
//! those of the public web player and can be overridden in the source.
//!
//! Playback: signed (md5) `GET {base}/track/getFileUrl` returns a temporary
//! HTTP URL — playback then goes through the usual seekable HTTP reader
//! (`HttpSource::open_url`). Tracks are addressed by the URI
//! `src://<id>/track/<track_id>` resolved at playback time (token refreshed if
//! necessary).

use std::sync::Mutex;

use async_trait::async_trait;
use auris_core::{AudioFormat, AurisError, BrowseEntry, Result, Source, SourceKind};
use md5::{Digest, Md5};
use serde_json::Value;

use crate::{SeekRead, SourceBackend, http::HttpSource, make_uri};

pub const DEFAULT_API_BASE: &str = "https://www.qobuz.com/api.json/0.2";
/// public app_id of the Qobuz web player (overridable in the source).
pub const DEFAULT_APP_ID: &str = "950096963";

/// Qobuz format requested according to the quality setting.
fn format_id_for(quality: &str) -> u32 {
    match quality.to_lowercase().as_str() {
        "mp3" => 5,  // MP3 320 kbps
        "flac" => 6, // FLAC 16-bit / 44.1 kHz
        _ => 27,     // Hi-Res 24-bit (up to 24/192 depending on the track)
    }
}

/// md5 signature of `track/getFileUrl` (public formula of open clients).
fn file_url_sig(app_secret: &str, format_id: u32, track_id: &str, ts: u64) -> String {
    let mut h = Md5::new();
    h.update(format!(
        "trackgetFileUrlformat_id{format_id}intentstreamtrack_id{track_id}{ts}{app_secret}"
    ));
    h.finalize().iter().map(|b| format!("{b:02x}")).collect()
}

fn get_str(v: &Value, key: &str) -> Option<String> {
    v.get(key).and_then(|x| {
        x.as_str()
            .map(|s| s.to_string())
            .or_else(|| x.as_i64().map(|n| n.to_string()))
    })
}

fn get_u64(v: &Value, key: &str) -> Option<u64> {
    v.get(key).and_then(|x| x.as_u64())
}

fn get_f64(v: &Value, key: &str) -> Option<f64> {
    v.get(key).and_then(|x| x.as_f64())
}

/// Qobuz HTTP client (blocking, like the other network sources).
#[derive(Clone)]
struct QobuzClient {
    api_base: String,
    app_id: String,
    app_secret: String,
    user: String,
    password: String,
    format_id: u32,
    /// (user_auth_token, user_id) cached after login.
    session: std::sync::Arc<Mutex<Option<(String, String)>>>,
    /// True when the session comes from a pasted user_auth_token (#289):
    /// no user/password login is possible, so a rejected token is a hard
    /// error (the user must paste a fresh token), not a re-login.
    preset_token: bool,
}

impl QobuzClient {
    fn new(
        api_base: &str,
        app_id: &str,
        app_secret: &str,
        user: &str,
        password: &str,
        quality: &str,
    ) -> Self {
        QobuzClient {
            api_base: api_base.trim_end_matches('/').to_string(),
            app_id: app_id.to_string(),
            app_secret: app_secret.to_string(),
            user: user.to_string(),
            password: password.to_string(),
            format_id: format_id_for(quality),
            session: std::sync::Arc::new(Mutex::new(None)),
            preset_token: false,
        }
    }

    /// Client authenticated by a pasted `user_auth_token` (#289 — Qobuz has
    /// no public OAuth redirect, and Google accounts have no password to
    /// send to `user/login`). The user id is resolved lazily via
    /// `GET /user/get` on first use.
    fn with_token(
        api_base: &str,
        app_id: &str,
        app_secret: &str,
        user_auth_token: &str,
        quality: &str,
    ) -> Self {
        QobuzClient {
            api_base: api_base.trim_end_matches('/').to_string(),
            app_id: app_id.to_string(),
            app_secret: app_secret.to_string(),
            user: String::new(),
            password: String::new(),
            format_id: format_id_for(quality),
            session: std::sync::Arc::new(Mutex::new(
                // Empty token = degraded mode (like Tidal #290): the source
                // builds fine, API calls return a clear "not connected" error.
                if user_auth_token.is_empty() {
                    None
                } else {
                    Some((user_auth_token.to_string(), String::new()))
                },
            )),
            preset_token: true,
        }
    }

    fn http(&self) -> reqwest::blocking::Client {
        reqwest::blocking::Client::builder()
            .timeout(std::time::Duration::from_secs(30))
            .build()
            .unwrap_or_else(|_| reqwest::blocking::Client::new())
    }

    fn login(&self) -> Result<(String, String)> {
        let url = format!("{}/user/login", self.api_base);
        let resp = self
            .http()
            .post(&url)
            .json(&serde_json::json!({
                "app_id": self.app_id,
                "username": self.user,
                "password": self.password,
            }))
            .send()
            .map_err(|e| AurisError::other(format!("qobuz login: {e}")))?;
        let status = resp.status();
        let body: Value = resp
            .json()
            .map_err(|e| AurisError::other(format!("qobuz login (json): {e}")))?;
        if !status.is_success() {
            return Err(AurisError::other(format!(
                "qobuz login refusé (HTTP {status}): {}",
                body.get("message").and_then(|m| m.as_str()).unwrap_or("")
            )));
        }
        let token = get_str(&body, "user_auth_token")
            .ok_or_else(|| AurisError::other("qobuz login: user_auth_token absent"))?;
        let user_id = body
            .get("user")
            .and_then(|u| get_u64(u, "id").map(|n| n.to_string()))
            .or_else(|| get_str(&body, "user_id"))
            .ok_or_else(|| AurisError::other("qobuz login: user.id absent"))?;
        Ok((token, user_id))
    }

    fn ensure_session(&self) -> Result<(String, String)> {
        {
            let guard = self.session.lock().unwrap();
            if let Some(s) = guard.clone() {
                // Preset token (#289): resolve the user id once via /user/get
                // (needed by /favorite/get?user_id=...).
                if self.preset_token && s.1.is_empty() {
                    drop(guard);
                    if let Ok(uid) = self.fetch_user_id(&s.0) {
                        let mut guard = self.session.lock().unwrap();
                        if let Some(cur) = guard.clone() {
                            *guard = Some((cur.0, uid.clone()));
                        }
                        return Ok((s.0, uid));
                    }
                    return Ok(s);
                }
                return Ok(s);
            }
        }
        if self.preset_token {
            // No pasted token (#289): not connected, and no credentials to
            // log in with — fail fast with a clear message.
            return Err(AurisError::other(
                "qobuz: non connecté — collez un user_auth_token (bouton Connecter, #289) ou renseignez user/password",
            ));
        }
        let s = self.login()?;
        *self.session.lock().unwrap() = Some(s.clone());
        Ok(s)
    }

    /// `GET /user/get` with a preset token — best-effort user id resolution.
    fn fetch_user_id(&self, token: &str) -> Result<String> {
        let url = format!("{}/user/get", self.api_base);
        let resp = self
            .http()
            .get(&url)
            .header("X-App-Id", &self.app_id)
            .header("X-App-Secret", &self.app_secret)
            .header("X-User-Auth-Token", token)
            .send()
            .map_err(|e| AurisError::other(format!("qobuz user/get: {e}")))?;
        let body: Value = resp
            .json()
            .map_err(|e| AurisError::other(format!("qobuz user/get (json): {e}")))?;
        get_str(&body, "id")
            .or_else(|| body.get("user").and_then(|u| get_str(u, "id")))
            .ok_or_else(|| AurisError::other("qobuz user/get: id absent"))
    }

    /// Authenticated GET on the API; re-login once if the token is rejected.
    fn get(&self, path: &str, params: &[(&str, String)]) -> Result<Value> {
        let url = format!("{}{}", self.api_base, path);
        let mut last_err = String::new();
        for attempt in 0..2 {
            if attempt == 1 {
                if self.preset_token {
                    // No credentials to re-login with (#289): surface the
                    // rejection — the user must paste a fresh token.
                    return Err(AurisError::other(
                        "qobuz: token de session rejeté — collez un nouveau user_auth_token (#289)",
                    ));
                }
                // Token rejected: invalidate it to force a re-login.
                *self.session.lock().unwrap() = None;
            }
            let (token, _) = self.ensure_session()?;
            let resp = self
                .http()
                .get(&url)
                .header("X-App-Id", &self.app_id)
                .header("X-App-Secret", &self.app_secret)
                .header("X-User-Auth-Token", &token)
                .query(params)
                .send()
                .map_err(|e| AurisError::other(format!("qobuz {path}: {e}")))?;
            let status = resp.status();
            let body: Value = resp
                .json()
                .map_err(|e| AurisError::other(format!("qobuz {path} (json): {e}")))?;
            if status == 401 || status == 403 {
                last_err = format!("auth refusée (HTTP {status})");
                continue;
            }
            if !status.is_success() {
                return Err(AurisError::other(format!(
                    "qobuz {path} a échoué (HTTP {status}): {}",
                    body.get("message").and_then(|m| m.as_str()).unwrap_or("")
                )));
            }
            return Ok(body);
        }
        Err(AurisError::other(format!(
            "qobuz {path}: {last_err} après re-login"
        )))
    }

    /// Signed stream URL of a track (temporary, resolved at playback time).
    fn track_url(&self, track_id: &str) -> Result<(String, Option<AudioFormat>)> {
        let ts = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_secs())
            .unwrap_or(0);
        let sig = file_url_sig(&self.app_secret, self.format_id, track_id, ts);
        let body = self.get(
            "/track/getFileUrl",
            &[
                ("track_id", track_id.to_string()),
                ("format_id", self.format_id.to_string()),
                ("intent", "stream".to_string()),
                ("request_ts", ts.to_string()),
                ("request_sig", sig),
            ],
        )?;
        let url = get_str(&body, "url")
            .ok_or_else(|| AurisError::other("qobuz getFileUrl: url absente"))?;
        let format = match (get_f64(&body, "sampling_rate"), get_f64(&body, "bit_depth")) {
            (Some(sr), Some(bits)) if sr > 0.0 && bits > 0.0 => Some(AudioFormat::Pcm {
                sample_rate: sr as u32,
                bits: bits as u8,
                channels: 2,
            }),
            _ => None,
        };
        Ok((url, format))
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

fn track_entry(
    src_id: &str,
    track_id: &str,
    name: &str,
    format: Option<AudioFormat>,
) -> BrowseEntry {
    BrowseEntry {
        name: name.to_string(),
        uri: make_uri(src_id, &format!("track/{track_id}")),
        is_dir: false,
        size: None,
        format,
        is_audio: true,
    }
}

fn album_dir(src_id: &str, album: &Value) -> BrowseEntry {
    let id = get_str(album, "id").unwrap_or_default();
    let title = get_str(album, "title").unwrap_or_else(|| "Album".into());
    let title = match get_str(album, "version").filter(|v| !v.is_empty()) {
        Some(v) => format!("{title} ({v})"),
        None => title,
    };
    let artist = artist_name_of(album);
    cache_cover("album", &id, image_of(album));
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
    let id = get_str(artist, "id").unwrap_or_default();
    let name = get_str(artist, "name").unwrap_or_else(|| "Artiste".into());
    cache_cover("artist", &id, image_of(artist));
    BrowseEntry {
        name,
        uri: make_uri(src_id, &format!("artist/{id}")),
        is_dir: true,
        size: None,
        format: None,
        is_audio: false,
    }
}

/// Approximate audio format of an album (from its metadata).
fn album_format(album: &Value) -> Option<AudioFormat> {
    let sr = get_f64(album, "maximum_sampling_rate").unwrap_or(44100.0);
    let bits = get_f64(album, "maximum_bit_depth").unwrap_or(16.0);
    if sr <= 0.0 {
        return None;
    }
    Some(AudioFormat::Pcm {
        sample_rate: sr as u32,
        bits: bits as u8,
        channels: 2,
    })
}

/// Tracks of an album (/album/get response with extra=tracks).
fn album_tracks(src_id: &str, album: &Value) -> Vec<BrowseEntry> {
    let fmt = album_format(album);
    album
        .get("tracks")
        .and_then(|t| t.get("items"))
        .and_then(|i| i.as_array())
        .map(|tracks| {
            tracks
                .iter()
                .filter_map(|t| {
                    let id = get_str(t, "id")?;
                    let title = get_str(t, "title").unwrap_or_else(|| "Piste".into());
                    let artist = artist_name_of(t);
                    let dur = get_f64(t, "duration").unwrap_or(0.0);
                    let name = format!(
                        "{}. {} — {} ({:02}:{:02})",
                        get_u64(t, "track_number").unwrap_or(0),
                        artist,
                        title,
                        (dur / 60.0) as u32,
                        (dur % 60.0) as u32
                    );
                    Some(track_entry(src_id, &id, &name, track_format(t).or(fmt)))
                })
                .collect()
        })
        .unwrap_or_default()
}

fn track_name(t: &Value) -> String {
    format!(
        "{} — {}",
        artist_name_of(t),
        get_str(t, "title").unwrap_or_default()
    )
}

// ---------- web-player parity helpers (#510, pure + testable) ----------

/// Items of a listing response: nested `<container>.items`
/// (`album/getFeatured` -> `albums.items`) or top-level `items`
/// (web-player `discover/*`, `favorite/getNewReleases`, `award/explore`).
fn items_of<'a>(body: &'a Value, container: &str) -> Vec<&'a Value> {
    body.get(container)
        .and_then(|c| c.get("items"))
        .and_then(|i| i.as_array())
        .or_else(|| body.get("items").and_then(|i| i.as_array()))
        .map(|a| a.iter().collect())
        .unwrap_or_default()
}

/// Best artist name of an item: `artist.name`, else `artists[0].name`
/// (discover/* shape), else `performer.name` (playlist tracks).
fn artist_name_of(v: &Value) -> String {
    v.get("artist")
        .and_then(|a| get_str(a, "name"))
        .or_else(|| {
            v.get("artists")
                .and_then(|a| a.as_array())
                .and_then(|arr| arr.first())
                .and_then(|a| get_str(a, "name"))
        })
        .or_else(|| v.get("performer").and_then(|p| get_str(p, "name")))
        .unwrap_or_default()
}

/// Cover image URL of an item: string `image` field (story, label page) or
/// `image.{large,mega,rectangle,thumbnail,small}` object, else `picture`.
fn image_of(v: &Value) -> Option<String> {
    if let Some(s) = get_str(v, "image").filter(|s| s.starts_with("http")) {
        return Some(s);
    }
    if let Some(img) = v.get("image") {
        for key in [
            "large",
            "mega",
            "extralarge",
            "rectangle",
            "thumbnail",
            "small",
        ] {
            if let Some(s) = get_str(img, key).filter(|s| !s.is_empty()) {
                return Some(s);
            }
        }
    }
    get_str(v, "picture").filter(|s| !s.is_empty())
}

/// Cover of a playlist item: `images300[0]`, else `image.covers[0]`,
/// else the generic `image_of` (image.rectangle...).
fn playlist_image_of(p: &Value) -> Option<String> {
    if let Some(u) = p
        .get("images300")
        .and_then(|a| a.as_array())
        .and_then(|a| a.first())
        .and_then(|x| x.as_str())
        .filter(|s| !s.is_empty())
    {
        return Some(u.to_string());
    }
    if let Some(u) = p
        .get("image")
        .and_then(|i| i.get("covers"))
        .and_then(|c| c.as_array())
        .and_then(|a| a.first())
        .and_then(|x| x.as_str())
        .filter(|s| !s.is_empty())
    {
        return Some(u.to_string());
    }
    image_of(p)
}

/// Disk-cache a cover URL discovered during a listing, so the per-card
/// `cover_url` calls (#246) do not trigger one API call per entry.
fn cache_cover(kind: &str, id: &str, url: Option<String>) {
    if let Some(u) = url.filter(|s| !s.is_empty()) {
        crate::cache::put("qobuz", &format!("cover-{kind}-{id}"), &u);
    }
}

/// Cached cover URL (24 h TTL), if a listing already provided it.
fn cached_cover(kind: &str, id: &str) -> Option<String> {
    crate::cache::get(
        "qobuz",
        &format!("cover-{kind}-{id}"),
        std::time::Duration::from_secs(24 * 3600),
    )
    .filter(|s| !s.is_empty())
}

fn playlist_dir(src_id: &str, p: &Value, with_owner: bool) -> Option<BrowseEntry> {
    let id = get_str(p, "id")?;
    let mut name = get_str(p, "name").unwrap_or_else(|| "Playlist".into());
    if with_owner
        && let Some(owner) = p
            .get("owner")
            .and_then(|o| get_str(o, "name"))
            .filter(|s| !s.is_empty())
    {
        name = format!("{name} — {owner}");
    }
    cache_cover("playlist", &id, playlist_image_of(p));
    Some(dir(src_id, &format!("playlist/{id}"), &name))
}

fn label_dir(src_id: &str, l: &Value) -> Option<BrowseEntry> {
    let id = get_str(l, "id")?;
    let name = get_str(l, "name").unwrap_or_else(|| "Label".into());
    cache_cover("label", &id, image_of(l));
    Some(dir(src_id, &format!("label/{id}"), &name))
}

fn award_dir(src_id: &str, a: &Value) -> Option<BrowseEntry> {
    let id = get_str(a, "id")?;
    let name = get_str(a, "name")
        .or_else(|| a.get("magazine").and_then(|m| get_str(m, "name")))
        .unwrap_or_else(|| "Distinction".into());
    cache_cover("award", &id, image_of(a));
    Some(dir(src_id, &format!("award/{id}"), &name))
}

/// Magazine article: non-playable entry (kept by the browse filter, #510).
fn story_entry(src_id: &str, s: &Value) -> Option<BrowseEntry> {
    let id = get_str(s, "id")?;
    let title = get_str(s, "title").unwrap_or_else(|| "Article".into());
    cache_cover("story", &id, image_of(s));
    Some(BrowseEntry {
        name: title,
        uri: make_uri(src_id, &format!("story/{id}")),
        is_dir: false,
        size: None,
        format: None,
        is_audio: false,
    })
}

/// Localized name of a playlist tag: `name_json` is a JSON string of
/// locales (`{"fr": "...", "en": "..."}`).
fn tag_name(tag: &Value) -> String {
    if let Some(nj) = get_str(tag, "name_json")
        && let Ok(locales) = serde_json::from_str::<Value>(&nj)
    {
        for loc in ["fr", "en"] {
            if let Some(n) = locales
                .get(loc)
                .and_then(|v| v.as_str())
                .filter(|s| !s.is_empty())
            {
                return n.to_string();
            }
        }
    }
    get_str(tag, "name")
        .or_else(|| get_str(tag, "slug"))
        .unwrap_or_else(|| "Tag".into())
}

fn tag_dir(src_id: &str, tag: &Value) -> Option<BrowseEntry> {
    let slug = get_str(tag, "slug")?;
    Some(dir(src_id, &format!("discover/tag/{slug}"), &tag_name(tag)))
}

/// Audio format of a track from its own hi-res fields, else its album's.
fn track_format(t: &Value) -> Option<AudioFormat> {
    let album = t.get("album");
    let sr = get_f64(t, "maximum_sampling_rate")
        .or_else(|| album.and_then(|a| get_f64(a, "maximum_sampling_rate")));
    let bits = get_f64(t, "maximum_bit_depth")
        .or_else(|| album.and_then(|a| get_f64(a, "maximum_bit_depth")));
    match (sr, bits) {
        (Some(sr), Some(bits)) if sr > 0.0 && bits > 0.0 => Some(AudioFormat::Pcm {
            sample_rate: sr as u32,
            bits: bits as u8,
            channels: 2,
        }),
        _ => None,
    }
}

/// Playlist track entry: `pos. Artiste — Titre (mm:ss)` like play.qobuz.com.
fn playlist_track_entry(src_id: &str, t: &Value) -> Option<BrowseEntry> {
    let t = t.get("track").unwrap_or(t);
    let id = get_str(t, "id")?;
    let title = get_str(t, "title").unwrap_or_else(|| "Piste".into());
    let artist = artist_name_of(t);
    let dur = get_f64(t, "duration").unwrap_or(0.0);
    let dur_str = format!("({:02}:{:02})", (dur / 60.0) as u32, (dur % 60.0) as u32);
    let name = match get_u64(t, "position") {
        Some(p) => format!("{p}. {} — {} {}", artist, title, dur_str),
        None => format!("{} — {} {}", artist, title, dur_str),
    };
    let name = if artist.is_empty() {
        format!("{title} {dur_str}")
    } else {
        name
    };
    if let Some(album) = t.get("album") {
        cache_cover("track", &id, image_of(album));
    }
    Some(track_entry(src_id, &id, &name, track_format(t)))
}

/// Dedup entries by uri (a followed release appears under both its
/// artist and its label, #510).
fn dedup_entries(mut out: Vec<BrowseEntry>) -> Vec<BrowseEntry> {
    let mut seen = std::collections::HashSet::new();
    out.retain(|e| seen.insert(e.uri.clone()));
    out
}

/// Magazine front-page buckets: first matching `section_slug` wins
/// (`/news/editor-picks` counts as editor-picks, not plain news).
const STORY_SECTIONS: [(&str, &str); 7] = [
    ("editor-picks", "À la une"),
    ("news", "Actualités"),
    ("interviews", "Interviews"),
    ("hi-fi", "Hi-Fi"),
    ("panoramas", "Panoramas"),
    ("videos", "Vidéos"),
    ("other", "Autres"),
];

fn story_bucket(s: &Value) -> &'static str {
    let slugs: Vec<&str> = s
        .get("section_slugs")
        .and_then(|v| v.as_array())
        .map(|a| a.iter().filter_map(|x| x.as_str()).collect())
        .unwrap_or_default();
    for (slug, _) in STORY_SECTIONS.iter().take(STORY_SECTIONS.len() - 1) {
        if slugs.iter().any(|s| s.contains(&format!("/{slug}"))) {
            return slug;
        }
    }
    "other"
}

/// Album sections of the web-player discover page (#510):
/// (rel path, label, discover/* endpoint, album/getFeatured fallback type).
const DISCOVER_SECTIONS: [(&str, &str, &str, &str); 8] = [
    (
        "discover/new-releases",
        "Nouveautés",
        "/discover/newReleases",
        "new-releases",
    ),
    (
        "discover/best-sellers",
        "Meilleures ventes",
        "",
        "best-sellers",
    ),
    (
        "discover/most-streamed",
        "Les plus écoutés",
        "/discover/mostStreamed",
        "most-streamed",
    ),
    (
        "discover/editor-picks",
        "Sélections de la rédaction",
        "",
        "editor-picks",
    ),
    (
        "discover/press-awards",
        "Distinctions de la presse",
        "/discover/pressAward",
        "press-awards",
    ),
    (
        "discover/ideal-discography",
        "Discothèque idéale",
        "/discover/idealDiscography",
        "ideal-discography",
    ),
    (
        "discover/qobuzissims",
        "Qobuzissims",
        "/discover/qobuzissims",
        "qobuzissims",
    ),
    (
        "discover/album-of-the-week",
        "Album de la semaine",
        "/discover/albumOfTheWeek",
        "",
    ),
];

/// One discover album section (#510): web-player `discover/*` endpoint
/// first, `album/getFeatured` fallback when the endpoint is absent/failed.
fn discover_section(client: &QobuzClient, src_id: &str, rel: &str) -> Result<Vec<BrowseEntry>> {
    let (_, _, disc, featured) = DISCOVER_SECTIONS
        .iter()
        .find(|(p, ..)| *p == rel)
        .ok_or_else(|| AurisError::other(format!("chemin qobuz inconnu: {rel}")))?;
    if !disc.is_empty()
        && let Ok(body) = client.get(disc, &[("limit", "50".into()), ("offset", "0".into())])
    {
        return Ok(items_of(&body, "albums")
            .into_iter()
            .map(|a| album_dir(src_id, a))
            .collect());
    }
    let body = client.get(
        "/album/getFeatured",
        &[
            ("type", featured.to_string()),
            ("limit", "50".into()),
            ("offset", "0".into()),
        ],
    )?;
    Ok(items_of(&body, "albums")
        .into_iter()
        .map(|a| album_dir(src_id, a))
        .collect())
}

/// Editorial playlists (`discover/playlists`, optionally filtered by
/// `tag_slug`), with `playlist/getFeatured` fallback (#510).
fn editorial_playlists(
    client: &QobuzClient,
    src_id: &str,
    tag_slug: Option<&str>,
) -> Result<Vec<BrowseEntry>> {
    let mut params = vec![("limit", "50".into()), ("offset", "0".into())];
    if let Some(slug) = tag_slug {
        params.push(("tag_slug", slug.to_string()));
    }
    if let Ok(body) = client.get("/discover/playlists", &params) {
        return Ok(items_of(&body, "playlists")
            .into_iter()
            .filter_map(|p| playlist_dir(src_id, p, true))
            .collect());
    }
    let body = client.get(
        "/playlist/getFeatured",
        &[("type", "editor-picks".into()), ("limit", "50".into())],
    )?;
    Ok(items_of(&body, "playlists")
        .into_iter()
        .filter_map(|p| playlist_dir(src_id, p, true))
        .collect())
}

/// New releases of followed artists + labels ("followed releases"
/// on play.qobuz.com/discover, #510).
fn followed_releases(client: &QobuzClient, src_id: &str) -> Result<Vec<BrowseEntry>> {
    let mut out = Vec::new();
    for kind in ["artists", "labels"] {
        if let Ok(body) = client.get(
            "/favorite/getNewReleases",
            &[("type", kind.into()), ("limit", "50".into())],
        ) {
            out.extend(
                items_of(&body, kind)
                    .into_iter()
                    .map(|a| album_dir(src_id, a)),
            );
        }
    }
    Ok(dedup_entries(out))
}

/// Stories of one magazine front-page bucket (#510).
fn story_section(client: &QobuzClient, src_id: &str, bucket: &str) -> Result<Vec<BrowseEntry>> {
    let body = client.get(
        "/story/search",
        &[
            ("query", "a".into()),
            ("limit", "200".into()),
            ("offset", "0".into()),
        ],
    )?;
    Ok(items_of(&body, "stories")
        .into_iter()
        .filter(|s| story_bucket(s) == bucket)
        .filter_map(|s| story_entry(src_id, s))
        .collect())
}

/// One favorites category of the personal library (play.qobuz.com
/// /user-library, #510). `playlists` goes through `getUserPlaylists`
/// (`favorite/getUserFavorites` rejects it), the other types through
/// `favorite/getUserFavorites` (`favorite/get` 503s on labels/awards).
fn favorites_listing(client: &QobuzClient, src_id: &str, kind: &str) -> Result<Vec<BrowseEntry>> {
    let (_, uid) = client.ensure_session()?;
    if kind == "playlists" {
        let body = client.get(
            "/playlist/getUserPlaylists",
            &[
                ("user_id", uid),
                ("limit", "100".into()),
                ("offset", "0".into()),
            ],
        )?;
        return Ok(items_of(&body, "playlists")
            .into_iter()
            .filter_map(|p| playlist_dir(src_id, p, false))
            .collect());
    }
    let body = client.get(
        "/favorite/getUserFavorites",
        &[
            ("user_id", uid),
            ("type", kind.into()),
            ("limit", "200".into()),
        ],
    )?;
    Ok(match kind {
        "albums" => items_of(&body, "albums")
            .into_iter()
            .map(|a| album_dir(src_id, a))
            .collect(),
        "artists" => items_of(&body, "artists")
            .into_iter()
            .map(|a| artist_dir(src_id, a))
            .collect(),
        "tracks" => items_of(&body, "tracks")
            .into_iter()
            .filter_map(|t| {
                let id = get_str(t, "id")?;
                Some(track_entry(src_id, &id, &track_name(t), track_format(t)))
            })
            .collect(),
        "labels" => items_of(&body, "labels")
            .into_iter()
            .filter_map(|l| label_dir(src_id, l))
            .collect(),
        "awards" => items_of(&body, "awards")
            .into_iter()
            .filter_map(|a| award_dir(src_id, a))
            .collect(),
        "articles" => items_of(&body, "articles")
            .into_iter()
            .filter_map(|s| story_entry(src_id, s))
            .collect(),
        _ => return Err(AurisError::other(format!("favoris qobuz inconnus: {kind}"))),
    })
}

/// Qobuz navigation (synchronous, offloaded to spawn_blocking by the
/// backend). Tree mirrors play.qobuz.com (#510): root = Discover /
/// Magazine / Favorites / My playlists (French labels, as before).
fn list_sync(client: &QobuzClient, src_id: &str, rel_path: &str) -> Result<Vec<BrowseEntry>> {
    let rel = rel_path.trim_matches('/');
    match rel {
        "" => Ok(vec![
            dir(src_id, "discover", "Découvrir"),
            dir(src_id, "magazine", "Magazine"),
            dir(src_id, "favorites", "Favoris"),
            dir(src_id, "playlists", "Mes playlists"),
        ]),
        "discover" => {
            let mut out: Vec<BrowseEntry> = DISCOVER_SECTIONS
                .iter()
                .map(|(p, label, ..)| dir(src_id, p, label))
                .collect();
            out.push(dir(src_id, "discover/followed-releases", "Sorties suivies"));
            out.push(dir(src_id, "discover/playlists", "Playlists Qobuz"));
            out.push(dir(src_id, "discover/tags", "Tags"));
            Ok(out)
        }
        "discover/followed-releases" => followed_releases(client, src_id),
        "discover/playlists" => editorial_playlists(client, src_id, None),
        "discover/tags" => {
            let body = client.get("/playlist/getTags", &[("limit", "200".into())])?;
            Ok(body
                .get("tags")
                .and_then(|t| t.as_array())
                .map(|tags| {
                    tags.iter()
                        .filter(|t| {
                            t.get("is_discover")
                                .and_then(|d| d.as_bool())
                                .unwrap_or(false)
                        })
                        .filter_map(|t| tag_dir(src_id, t))
                        .collect()
                })
                .unwrap_or_default())
        }
        "magazine" => Ok(vec![
            dir(src_id, "magazine/stories", "Stories"),
            dir(src_id, "magazine/awards", "Distinctions de la presse"),
        ]),
        "magazine/stories" => Ok(STORY_SECTIONS
            .iter()
            .map(|(slug, label)| dir(src_id, &format!("magazine/stories/{slug}"), label))
            .collect()),
        "magazine/awards" => {
            let body = client.get("/award/explore", &[("limit", "50".into())])?;
            Ok(items_of(&body, "awards")
                .into_iter()
                .filter_map(|a| award_dir(src_id, a))
                .collect())
        }
        "favorites" => Ok(vec![
            dir(src_id, "favorites/albums", "Albums"),
            dir(src_id, "favorites/artists", "Artistes"),
            dir(src_id, "favorites/tracks", "Pistes"),
            dir(src_id, "favorites/playlists", "Playlists"),
            dir(src_id, "favorites/labels", "Labels"),
            dir(src_id, "favorites/awards", "Récompenses"),
            dir(src_id, "favorites/articles", "Articles"),
        ]),
        "playlists" => favorites_listing(client, src_id, "playlists"),
        other => {
            if let Some(rest) = other.strip_prefix("discover/") {
                if let Some(slug) = rest.strip_prefix("tag/") {
                    return editorial_playlists(client, src_id, Some(slug));
                }
                return discover_section(client, src_id, other);
            }
            if let Some(bucket) = other.strip_prefix("magazine/stories/") {
                return story_section(client, src_id, bucket);
            }
            if let Some(kind) = other.strip_prefix("favorites/") {
                return favorites_listing(client, src_id, kind);
            }
            if let Some(id) = other.strip_prefix("album/") {
                // #538: /album/get rejects extra=tracks (HTTP 400) — tracks
                // are part of the default response, only `limit` is needed.
                let body = client.get(
                    "/album/get",
                    &[("album_id", id.to_string()), ("limit", "200".into())],
                )?;
                // the album cover doubles as track cover until track/get runs
                if let Some(img) = image_of(&body)
                    && let Some(tracks) = body
                        .get("tracks")
                        .and_then(|t| t.get("items"))
                        .and_then(|i| i.as_array())
                {
                    for t in tracks {
                        if let Some(tid) = get_str(t, "id") {
                            cache_cover("track", &tid, Some(img.clone()));
                        }
                    }
                }
                return Ok(album_tracks(src_id, &body));
            }
            if let Some(id) = other.strip_prefix("artist/") {
                let body = client.get(
                    "/artist/get",
                    &[
                        ("artist_id", id.to_string()),
                        ("extra", "albums".into()),
                        ("limit", "100".into()),
                    ],
                )?;
                cache_cover("artist", id, image_of(&body));
                return Ok(items_of(&body, "albums")
                    .into_iter()
                    .map(|a| album_dir(src_id, a))
                    .collect());
            }
            if let Some(id) = other.strip_prefix("playlist/") {
                let body = client.get(
                    "/playlist/get",
                    &[
                        ("playlist_id", id.to_string()),
                        ("extra", "tracks".into()),
                        ("limit", "500".into()),
                    ],
                )?;
                cache_cover("playlist", id, playlist_image_of(&body));
                return Ok(items_of(&body, "tracks")
                    .into_iter()
                    .filter_map(|t| playlist_track_entry(src_id, t))
                    .collect());
            }
            if let Some(id) = other.strip_prefix("label/") {
                let body = client.get(
                    "/label/getAlbums",
                    &[("label_id", id.to_string()), ("limit", "100".into())],
                )?;
                return Ok(items_of(&body, "albums")
                    .into_iter()
                    .map(|a| album_dir(src_id, a))
                    .collect());
            }
            if let Some(id) = other.strip_prefix("award/") {
                let body = client.get(
                    "/award/getAlbums",
                    &[("award_id", id.to_string()), ("limit", "100".into())],
                )?;
                return Ok(items_of(&body, "awards")
                    .into_iter()
                    .map(|a| album_dir(src_id, a))
                    .collect());
            }
            if let Some(q) = other.strip_prefix("search/") {
                return search_sync(client, src_id, &crate::percent_decode(q));
            }
            Err(AurisError::other(format!(
                "chemin qobuz inconnu: {rel_path}"
            )))
        }
    }
}

/// Qobuz search (albums + artists + tracks).
fn search_sync(client: &QobuzClient, src_id: &str, query: &str) -> Result<Vec<BrowseEntry>> {
    let q = query.trim();
    if q.is_empty() {
        return Ok(vec![]);
    }
    let body = client.get(
        "/search",
        &[
            ("query", q.to_string()),
            ("limit", "20".into()),
            ("type", "albums,artists,tracks".into()),
        ],
    )?;
    let mut out = Vec::new();
    if let Some(albums) = body
        .get("albums")
        .and_then(|a| a.get("items"))
        .and_then(|i| i.as_array())
    {
        out.extend(albums.iter().map(|a| album_dir(src_id, a)));
    }
    if let Some(artists) = body
        .get("artists")
        .and_then(|a| a.get("items"))
        .and_then(|i| i.as_array())
    {
        out.extend(artists.iter().map(|a| artist_dir(src_id, a)));
    }
    if let Some(tracks) = body
        .get("tracks")
        .and_then(|a| a.get("items"))
        .and_then(|i| i.as_array())
    {
        out.extend(tracks.iter().filter_map(|t| {
            let id = get_str(t, "id")?;
            Some(track_entry(src_id, &id, &track_name(t), track_format(t)))
        }));
    }
    // magazine articles matching the query (story/search requires a query)
    if let Ok(sb) = client.get(
        "/story/search",
        &[
            ("query", q.to_string()),
            ("limit", "10".into()),
            ("offset", "0".into()),
        ],
    ) {
        out.extend(
            items_of(&sb, "stories")
                .into_iter()
                .filter_map(|s| story_entry(src_id, s)),
        );
    }
    Ok(out)
}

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
mod tests {
    use super::*;
    use serde_json::json;

    // Struct literal, not QobuzClient::new: a literal passed to a
    // credential-named function parameter is flagged by CodeQL
    // (struct field init is not).
    fn mock_client(api_base: &str) -> QobuzClient {
        QobuzClient {
            api_base: api_base.trim_end_matches('/').to_string(),
            app_id: "1".to_string(),
            app_secret: "xx".to_string(),
            user: "u".to_string(),
            password: "p".to_string(),
            format_id: format_id_for("hires"),
            session: std::sync::Arc::new(std::sync::Mutex::new(None)),
            preset_token: false,
        }
    }

    fn client() -> QobuzClient {
        mock_client("http://localhost")
    }

    #[test]
    fn format_id_mapping() {
        assert_eq!(format_id_for("mp3"), 5);
        assert_eq!(format_id_for("flac"), 6);
        assert_eq!(format_id_for("hires"), 27);
        assert_eq!(format_id_for(""), 27);
    }

    #[test]
    fn file_url_sig_stable() {
        let sig = file_url_sig("xx", 27, "12345", 1700000000);
        assert_eq!(sig.len(), 32);
        assert_eq!(sig, file_url_sig("xx", 27, "12345", 1700000000));
        assert_ne!(sig, file_url_sig("xx", 6, "12345", 1700000000));
    }

    #[test]
    fn parse_album_tracks() {
        let album = json!({
            "id": 999,
            "title": "Kind of Blue",
            "maximum_sampling_rate": 192000.0,
            "maximum_bit_depth": 24.0,
            "tracks": {"items": [
                {"id": 1, "title": "So What", "track_number": 1, "duration": 545.0,
                 "artist": {"name": "Miles Davis"}},
                {"id": 2, "title": "Freddie Freeloader", "track_number": 2, "duration": 592.0}
            ]}
        });
        let tracks = album_tracks("q1", &album);
        assert_eq!(tracks.len(), 2);
        assert!(tracks[0].uri.ends_with("/track/1"), "{}", tracks[0].uri);
        assert!(tracks[0].name.contains("Miles Davis"));
        assert!(tracks[0].name.contains("09:05"));
        assert!(tracks[0].is_audio);
        match tracks[0].format.unwrap() {
            AudioFormat::Pcm {
                sample_rate, bits, ..
            } => {
                assert_eq!(sample_rate, 192000);
                assert_eq!(bits, 24);
            }
            _ => panic!("attendu PCM"),
        }
    }

    #[test]
    fn root_listing_dirs() {
        let entries = list_sync(&client(), "q1", "").unwrap();
        assert_eq!(entries.len(), 4);
        assert!(entries.iter().all(|e| e.is_dir));
        assert!(entries[0].uri.ends_with("/discover"));
        assert!(entries[1].uri.ends_with("/magazine"));
        assert!(entries[2].uri.ends_with("/favorites"));
        assert!(entries[3].uri.ends_with("/playlists"));
    }

    #[test]
    fn discover_and_favorites_and_magazine_dirs() {
        let d = list_sync(&client(), "q1", "discover").unwrap();
        assert_eq!(d.len(), DISCOVER_SECTIONS.len() + 3);
        assert!(d.iter().all(|e| e.is_dir));
        assert!(
            d.iter()
                .any(|e| e.uri.ends_with("/discover/followed-releases"))
        );
        assert!(d.iter().any(|e| e.uri.ends_with("/discover/playlists")));
        assert!(d.iter().any(|e| e.uri.ends_with("/discover/tags")));
        let f = list_sync(&client(), "q1", "favorites").unwrap();
        assert_eq!(f.len(), 7);
        assert!(f.iter().any(|e| e.uri.ends_with("/favorites/labels")));
        assert!(f.iter().any(|e| e.uri.ends_with("/favorites/articles")));
        let m = list_sync(&client(), "q1", "magazine").unwrap();
        assert_eq!(m.len(), 2);
        assert!(m[0].uri.ends_with("/magazine/stories"));
        let s = list_sync(&client(), "q1", "magazine/stories").unwrap();
        assert_eq!(s.len(), STORY_SECTIONS.len());
    }

    #[test]
    fn unknown_path_err() {
        assert!(list_sync(&client(), "q1", "nimportequoi").is_err());
        assert!(list_sync(&client(), "q1", "discover/nimportequoi").is_err());
    }

    #[test]
    fn items_of_nested_and_top_level() {
        let nested = json!({"albums": {"items": [{"id": 1}]}});
        assert_eq!(items_of(&nested, "albums").len(), 1);
        let top = json!({"items": [{"id": "a"}, {"id": "b"}], "has_more": false});
        assert_eq!(items_of(&top, "albums").len(), 2);
        assert!(items_of(&json!({}), "albums").is_empty());
    }

    #[test]
    fn artist_name_of_shapes() {
        assert_eq!(artist_name_of(&json!({"artist": {"name": "A"}})), "A");
        assert_eq!(artist_name_of(&json!({"artists": [{"name": "B"}]})), "B");
        assert_eq!(artist_name_of(&json!({"performer": {"name": "C"}})), "C");
        assert_eq!(artist_name_of(&json!({"title": "x"})), "");
    }

    #[test]
    fn image_of_shapes() {
        assert_eq!(
            image_of(&json!({"image": {"small": "s", "large": "L"}})).as_deref(),
            Some("L")
        );
        assert_eq!(
            image_of(&json!({"image": "https://cdn/x.jpg"})).as_deref(),
            Some("https://cdn/x.jpg")
        );
        assert_eq!(
            image_of(&json!({"picture": "https://cdn/p.jpg"})).as_deref(),
            Some("https://cdn/p.jpg")
        );
        assert_eq!(image_of(&json!({"id": 1})), None);
    }

    #[test]
    fn playlist_image_of_prefers_images300() {
        let p = json!({"images300": ["https://cdn/300.jpg"], "image": {"rectangle": "https://cdn/rect.jpg"}});
        assert_eq!(
            playlist_image_of(&p).as_deref(),
            Some("https://cdn/300.jpg")
        );
        let p2 = json!({"image": {"rectangle": "https://cdn/rect.jpg"}});
        assert_eq!(
            playlist_image_of(&p2).as_deref(),
            Some("https://cdn/rect.jpg")
        );
    }

    #[test]
    fn album_dir_discover_shape() {
        // discover/* items: string id, artists[] array, version, image object
        let a = json!({
            "id": "cyvigaa8g24sa", "title": "Dune", "version": "Live",
            "artists": [{"id": 7, "name": "Hans Zimmer"}],
            "image": {"large": "https://cdn/dune.jpg"}
        });
        let e = album_dir("q1", &a);
        assert_eq!(e.name, "Dune (Live) — Hans Zimmer");
        assert!(e.uri.ends_with("/album/cyvigaa8g24sa"), "{}", e.uri);
        assert!(e.is_dir);
    }

    #[test]
    fn playlist_dir_owner_and_name() {
        let p = json!({"id": 504746, "name": "An Introduction to Qobuz", "owner": {"name": "Qobuz UK"}});
        assert_eq!(
            playlist_dir("q1", &p, true).unwrap().name,
            "An Introduction to Qobuz — Qobuz UK"
        );
        assert_eq!(
            playlist_dir("q1", &p, false).unwrap().name,
            "An Introduction to Qobuz"
        );
        assert!(
            playlist_dir("q1", &p, false)
                .unwrap()
                .uri
                .ends_with("/playlist/504746")
        );
        assert!(playlist_dir("q1", &json!({"name": "x"}), false).is_none());
    }

    #[test]
    fn tag_name_from_name_json() {
        let tag = json!({"slug": "best-of", "name_json": "{\"fr\": \"Best of\", \"en\": \"Best of EN\"}", "is_discover": true});
        assert_eq!(tag_name(&tag), "Best of");
        let en_only = json!({"slug": "hires", "name_json": "{\"en\": \"Hi-Res\"}"});
        assert_eq!(tag_name(&en_only), "Hi-Res");
        let no_json = json!({"slug": "rock"});
        assert_eq!(tag_name(&no_json), "rock");
    }

    #[test]
    fn story_entry_non_audio() {
        let s = json!({"id": "ABC123", "title": "Qobuzissime : AMG", "image": "https://cdn/story.jpg", "section_slugs": ["/news"]});
        let e = story_entry("q1", &s).unwrap();
        assert_eq!(e.name, "Qobuzissime : AMG");
        assert!(!e.is_audio && !e.is_dir);
        assert!(e.uri.ends_with("/story/ABC123"));
        assert!(story_entry("q1", &json!({"title": "x"})).is_none());
    }

    #[test]
    fn story_bucket_priority() {
        assert_eq!(
            story_bucket(&json!({"section_slugs": ["/news/editor-picks", "/news"]})),
            "editor-picks"
        );
        assert_eq!(
            story_bucket(&json!({"section_slugs": ["/news/music-news"]})),
            "news"
        );
        assert_eq!(
            story_bucket(&json!({"section_slugs": ["/hi-fi/testing-ground"]})),
            "hi-fi"
        );
        assert_eq!(
            story_bucket(&json!({"section_slugs": ["/interviews"]})),
            "interviews"
        );
        assert_eq!(story_bucket(&json!({"section_slugs": ["/weird"]})), "other");
        assert_eq!(story_bucket(&json!({})), "other");
    }

    #[test]
    fn dedup_entries_by_uri() {
        let a = album_dir("q1", &json!({"id": "1", "title": "A"}));
        let b = album_dir("q1", &json!({"id": "2", "title": "B"}));
        let c = album_dir("q1", &json!({"id": "1", "title": "A2"}));
        let merged = dedup_entries(vec![a, b, c]);
        assert_eq!(merged.len(), 2);
        assert_eq!(merged[0].name, "A");
    }

    #[test]
    fn track_format_fields() {
        let t = json!({"maximum_sampling_rate": 192000.0, "maximum_bit_depth": 24.0});
        match track_format(&t).unwrap() {
            AudioFormat::Pcm {
                sample_rate, bits, ..
            } => {
                assert_eq!((sample_rate, bits), (192000, 24));
            }
            _ => panic!("attendu PCM"),
        }
        // fallback on the nested album
        let t2 = json!({"album": {"maximum_sampling_rate": 96000.0, "maximum_bit_depth": 24.0}});
        match track_format(&t2).unwrap() {
            AudioFormat::Pcm { sample_rate, .. } => assert_eq!(sample_rate, 96000),
            _ => panic!("attendu PCM"),
        }
        assert!(track_format(&json!({"id": 1})).is_none());
    }

    #[test]
    fn playlist_track_entry_named_like_web_player() {
        // flat playlist track item (playlist/get?extra=tracks)
        let t = json!({
            "id": 11, "title": "Your Freedom Is the End of Me", "position": 1,
            "performer": {"name": "Melanie De Biasio"}, "duration": 230.0,
            "maximum_sampling_rate": 48000.0, "maximum_bit_depth": 24.0,
            "album": {"image": {"large": "https://cdn/a.jpg"}}
        });
        let e = playlist_track_entry("q1", &t).unwrap();
        assert_eq!(
            e.name,
            "1. Melanie De Biasio — Your Freedom Is the End of Me (03:50)"
        );
        assert!(e.uri.ends_with("/track/11"));
        assert!(e.is_audio);
        match e.format.unwrap() {
            AudioFormat::Pcm {
                sample_rate, bits, ..
            } => assert_eq!((sample_rate, bits), (48000, 24)),
            _ => panic!("attendu PCM"),
        }
        // nested inside "track"
        let nested = json!({"track": {"id": 12, "title": "Hey Now", "duration": 5.0}});
        let e2 = playlist_track_entry("q1", &nested).unwrap();
        assert!(e2.name.contains("Hey Now (00:05)"), "{}", e2.name);
        assert!(e2.format.is_none());
    }

    /// Minimal sequential HTTP mock: answers one request per route, in order.
    fn mock_qobuz_server(
        routes: Vec<(&'static str, &'static str)>,
    ) -> (String, std::thread::JoinHandle<()>) {
        use std::io::{Read, Write};
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let port = listener.local_addr().unwrap().port();
        let h = std::thread::spawn(move || {
            for (needle, body) in routes {
                let (mut sock, _) = listener.accept().unwrap();
                let mut buf = [0u8; 65536];
                let n = sock.read(&mut buf).unwrap();
                let req = String::from_utf8_lossy(&buf[..n]).to_string();
                assert!(req.contains(needle), "attendu {needle} dans {req}");
                let resp = format!(
                    "HTTP/1.1 200 OK\r\ncontent-type: application/json\r\ncontent-length: {}\r\nconnection: close\r\n\r\n{}",
                    body.len(),
                    body
                );
                sock.write_all(resp.as_bytes()).unwrap();
            }
        });
        (format!("http://127.0.0.1:{port}/api.json/0.2"), h)
    }

    const LOGIN_OK: &str = r#"{"user_auth_token":"T","user":{"id":42}}"#;

    #[test]
    fn http_discover_section_album_cards() {
        let (base, h) = mock_qobuz_server(vec![
            ("/user/login", LOGIN_OK),
            (
                "/discover/newReleases",
                r#"{"items":[{"id":"abc123","title":"Dune","version":"Live","artists":[{"id":7,"name":"Hans Zimmer"}],"image":{"large":"https://cdn/d.jpg"},"track_count":12}],"has_more":false}"#,
            ),
        ]);
        let client = mock_client(&base);
        let entries = list_sync(&client, "q1", "discover/new-releases").unwrap();
        assert_eq!(entries.len(), 1);
        assert_eq!(entries[0].name, "Dune (Live) — Hans Zimmer");
        assert!(entries[0].uri.ends_with("/album/abc123"));
        h.join().unwrap();
    }

    #[test]
    fn http_playlist_tracks_named() {
        let (base, h) = mock_qobuz_server(vec![
            ("/user/login", LOGIN_OK),
            (
                "/playlist/get",
                r#"{"name":"An Introduction to Qobuz","images300":["https://cdn/p.jpg"],"tracks":{"items":[{"track":{"id":11,"title":"So What","performer":{"name":"Miles Davis"},"duration":545,"position":1,"maximum_sampling_rate":192000.0,"maximum_bit_depth":24.0,"album":{"image":{"large":"https://cdn/a.jpg"}}}}]}}"#,
            ),
        ]);
        let client = mock_client(&base);
        let entries = list_sync(&client, "q1", "playlist/504746").unwrap();
        assert_eq!(entries.len(), 1);
        assert_eq!(entries[0].name, "1. Miles Davis — So What (09:05)");
        assert!(entries[0].uri.ends_with("/track/11"));
        h.join().unwrap();
    }

    #[test]
    fn http_favorites_labels_via_get_user_favorites() {
        let (base, h) = mock_qobuz_server(vec![
            ("/user/login", LOGIN_OK),
            (
                "/favorite/getUserFavorites",
                r#"{"labels":{"items":[{"id":5,"name":"Nonesuch"}]},"user":{"id":42}}"#,
            ),
        ]);
        let client = mock_client(&base);
        let entries = list_sync(&client, "q1", "favorites/labels").unwrap();
        assert_eq!(entries.len(), 1);
        assert_eq!(entries[0].name, "Nonesuch");
        assert!(entries[0].uri.ends_with("/label/5"));
        h.join().unwrap();
    }

    #[test]
    fn http_magazine_awards_then_albums() {
        let (base, h) = mock_qobuz_server(vec![
            ("/user/login", LOGIN_OK),
            (
                "/award/explore",
                r#"{"items":[{"id":"aw1","name":"Qobuzissime","image":null,"magazine":{"name":"Qobuz"}}]}"#,
            ),
            (
                "/award/getAlbums",
                r#"{"items":[{"id":"al1","title":"The Meeting","artist":{"name":"AMG"},"image":{"large":"https://cdn/m.jpg"}}]}"#,
            ),
        ]);
        let client = mock_client(&base);
        let awards = list_sync(&client, "q1", "magazine/awards").unwrap();
        assert_eq!(awards.len(), 1);
        assert_eq!(awards[0].name, "Qobuzissime");
        assert!(awards[0].uri.ends_with("/award/aw1"));
        let albums = list_sync(&client, "q1", "award/aw1").unwrap();
        assert_eq!(albums.len(), 1);
        assert_eq!(albums[0].name, "The Meeting — AMG");
        h.join().unwrap();
    }

    #[test]
    fn http_album_get_sans_extra_invalide_538() {
        // #538: /album/get rejects extra=tracks with HTTP 400 (accepted:
        // albumsFromSameArtist, focus, focusAll, track_ids) — tracks are
        // returned by default, so the query must not carry `extra`.
        let (base, h) = mock_qobuz_server(vec![
            ("/user/login", LOGIN_OK),
            (
                "/album/get?album_id=abc&limit=200",
                r#"{"id":"abc","title":"Dune","tracks":{"items":[{"id":1,"title":"So What","duration":545.0}]}}"#,
            ),
        ]);
        let client = mock_client(&base);
        let entries = list_sync(&client, "q1", "album/abc").unwrap();
        assert_eq!(entries.len(), 1);
        assert!(entries[0].uri.ends_with("/track/1"), "{}", entries[0].uri);
        h.join().unwrap();
    }

    #[test]
    fn source_kind_serde() {
        let src: Source = serde_json::from_str(
            r#"{"id":"q","name":"Qobuz","enabled":true,"kind":"qobuz","user":"u","password":"p"}"#,
        )
        .unwrap();
        match &src.kind {
            SourceKind::Qobuz {
                quality, api_base, ..
            } => {
                assert_eq!(quality, "hires", "quality par défaut");
                assert!(api_base.is_none());
            }
            _ => panic!("attendu Qobuz"),
        }
        let s = serde_json::to_string(&src).unwrap();
        assert!(s.contains(r#""kind":"qobuz""#), "{s}");
    }
}
