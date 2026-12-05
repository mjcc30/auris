//! External integrations — #26: Last.fm scrobble + MusicBrainz record.
//!
//! - Last.fm: signed API (md5 of sorted `key+value` + secret). Flow
//!   `auth.getToken` → web authorization → `auth.getSession`, then
//!   `track.updateNowPlaying` at the start of each track and `track.scrobble`
//!   when the track has been played for more than half its duration (or 4 min,
//!   whichever is shorter; minimum duration 30 s, Last.fm rules).
//! - MusicBrainz: public WS2 (no key, User-Agent mandatory, 1 req/s).
//!   The recording entry enriches `GET /api/infos/{id}` (10 min cache).

use std::collections::BTreeMap;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use auris_core::{LastfmSettings, MusicBrainzSettings, PlayStatus, Track};
use serde_json::{json, Value};

use crate::AppState;

const LASTFM_API_DEFAULT: &str = "https://ws.audioscrobbler.com/2.0/";
const MB_API_DEFAULT: &str = "https://musicbrainz.org/ws/2";
/// MusicBrainz asks for 1 req/s max; we budget 1.1 s.
const MB_MIN_INTERVAL: Duration = Duration::from_millis(1100);
/// MusicBrainz cache TTL per track_id.
const MB_CACHE_TTL_SECS: i64 = 600;

// ---------- signature Last.fm ----------

/// `api_sig` Last.fm: md5 hex of the concatenation of `key+value` of all
/// parameters (except `format`/`callback`) sorted by key, followed by the secret.
pub fn api_sig(secret: &str, params: &BTreeMap<String, String>) -> String {
    use md5::{Digest, Md5};
    let mut h = Md5::new();
    for (k, v) in params {
        if k == "format" || k == "callback" {
            continue;
        }
        h.update(k.as_bytes());
        h.update(v.as_bytes());
    }
    h.update(secret.as_bytes());
    format!("{:x}", h.finalize())
}

/// Last.fm scrobble threshold (seconds): min(duration/2, 240 s), and only
/// if the track lasts more than 30 s. `None` = never scrobble.
pub fn scrobble_threshold(duration_secs: f64) -> Option<f64> {
    if duration_secs <= 30.0 {
        return None;
    }
    Some((duration_secs / 2.0).min(240.0))
}

// ---------- client Last.fm ----------

pub struct LastfmClient {
    http: reqwest::Client,
    api_url: String,
    cfg: LastfmSettings,
}

impl LastfmClient {
    pub fn new(cfg: LastfmSettings) -> Self {
        let http = reqwest::Client::builder()
            .timeout(Duration::from_secs(15))
            .build()
            .unwrap_or_else(|_| reqwest::Client::new());
        LastfmClient {
            http,
            api_url: cfg
                .api_url
                .clone()
                .filter(|u| !u.trim().is_empty())
                .unwrap_or_else(|| LASTFM_API_DEFAULT.into()),
            cfg,
        }
    }

    /// Calls a signed method. `extra` = method-specific parameters (without
    /// api_key/sk/format which are added here). Returns the decoded JSON or
    /// the Last.fm error message (`{"error": n, "message": "…"}`).
    pub async fn call(
        &self,
        method: &str,
        extra: &[(&str, String)],
        with_session: bool,
    ) -> Result<Value, String> {
        let mut params = BTreeMap::new();
        params.insert("method".to_string(), method.to_string());
        params.insert("api_key".to_string(), self.cfg.api_key.clone());
        if with_session {
            params.insert("sk".to_string(), self.cfg.session_key.clone());
        }
        for (k, v) in extra {
            params.insert(k.to_string(), v.clone());
        }
        let sig = api_sig(&self.cfg.shared_secret, &params);
        let mut form: Vec<(String, String)> =
            params.iter().map(|(k, v)| (k.clone(), v.clone())).collect();
        form.push(("api_sig".to_string(), sig));
        form.push(("format".to_string(), "json".to_string()));
        let resp = self
            .http
            .post(&self.api_url)
            .form(&form)
            .send()
            .await
            .map_err(|e| format!("lastfm http: {e}"))?;
        let status = resp.status();
        let body = resp.text().await.map_err(|e| format!("lastfm body: {e}"))?;
        let v: Value = serde_json::from_str(&body)
            .map_err(|_| format!("lastfm réponse non JSON (HTTP {status}): {body}"))?;
        if let (Some(err), Some(msg)) = (
            v.get("error").and_then(|e| e.as_i64()),
            v.get("message").and_then(|m| m.as_str()),
        ) {
            return Err(format!("lastfm erreur {err}: {msg}"));
        }
        Ok(v)
    }

    pub async fn now_playing(&self, t: &Track) -> Result<Value, String> {
        let mut extra: Vec<(&str, String)> =
            vec![("artist", t.artist.clone()), ("track", t.title.clone())];
        if !t.album.is_empty() && t.album != "Album inconnu" {
            extra.push(("album", t.album.clone()));
        }
        if let Some(d) = t.duration_secs {
            extra.push(("duration", (d.round() as i64).to_string()));
        }
        if let Some(n) = t.track_number {
            extra.push(("trackNumber", n.to_string()));
        }
        if let Some(m) = &t.mb_track_id {
            extra.push(("mbid", m.clone()));
        }
        self.call("track.updateNowPlaying", &extra, true).await
    }

    pub async fn scrobble(&self, t: &Track, timestamp: i64) -> Result<Value, String> {
        let mut extra: Vec<(&str, String)> = vec![
            ("artist", t.artist.clone()),
            ("track", t.title.clone()),
            ("timestamp", timestamp.to_string()),
        ];
        if !t.album.is_empty() && t.album != "Album inconnu" {
            extra.push(("album", t.album.clone()));
        }
        if let Some(d) = t.duration_secs {
            extra.push(("duration", (d.round() as i64).to_string()));
        }
        if let Some(n) = t.track_number {
            extra.push(("trackNumber", n.to_string()));
        }
        if let Some(m) = &t.mb_track_id {
            extra.push(("mbid", m.clone()));
        }
        self.call("track.scrobble", &extra, true).await
    }

    pub async fn user_info(&self) -> Result<Value, String> {
        self.call("user.getInfo", &[], true).await
    }

    /// `auth.getToken` — starts the authorization flow (no session needed).
    pub async fn auth_get_token(&self) -> Result<String, String> {
        let v = self.call("auth.getToken", &[], false).await?;
        v.get("token")
            .and_then(|t| t.as_str())
            .map(str::to_string)
            .ok_or_else(|| "lastfm: pas de token dans la réponse".to_string())
    }

    /// `auth.getSession` — exchanges the authorized token for a session key.
    pub async fn auth_get_session(&self, token: &str) -> Result<(String, String), String> {
        let v = self
            .call("auth.getSession", &[("token", token.to_string())], false)
            .await?;
        let sess = v
            .get("session")
            .ok_or_else(|| "lastfm: pas de session dans la réponse".to_string())?;
        let key = sess
            .get("key")
            .and_then(|k| k.as_str())
            .ok_or_else(|| "lastfm: pas de clé de session".to_string())?
            .to_string();
        let name = sess
            .get("name")
            .and_then(|n| n.as_str())
            .unwrap_or("")
            .to_string();
        Ok((key, name))
    }

    /// Web authorization URL to open to validate the token.
    pub fn auth_url(&self, token: &str) -> String {
        let base = if self.api_url.contains("audioscrobbler.com") {
            "https://www.last.fm/api/auth/".to_string()
        } else {
            // custom endpoint (tests): we append /api/auth/ next to it
            self.api_url
                .trim_end_matches('/')
                .rsplit_once('/')
                .map(|(h, _)| format!("{h}/api/auth/"))
                .unwrap_or_else(|| self.api_url.clone())
        };
        format!(
            "{base}?api_key={}&token={}",
            urlencode(&self.cfg.api_key),
            urlencode(token)
        )
    }
}

pub fn urlencode(s: &str) -> String {
    let mut out = String::with_capacity(s.len() * 3);
    for b in s.bytes() {
        match b {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'~' => {
                out.push(b as char)
            }
            _ => out.push_str(&format!("%{b:02X}")),
        }
    }
    out
}

// ---------- MusicBrainz ----------

pub struct MbClient {
    http: reqwest::Client,
    base: String,
    /// rate-limit 1 req/s (1.1 s budget) shared between all requests.
    last_req: Arc<Mutex<Instant>>,
}

impl MbClient {
    pub fn new(cfg: &MusicBrainzSettings) -> Self {
        let http = reqwest::Client::builder()
            .timeout(Duration::from_secs(15))
            .user_agent("auris/0.1 (https://auris.audio)")
            .build()
            .unwrap_or_else(|_| reqwest::Client::new());
        MbClient {
            http,
            base: cfg
                .api_url
                .clone()
                .filter(|u| !u.trim().is_empty())
                .unwrap_or_else(|| MB_API_DEFAULT.into())
                .trim_end_matches('/')
                .to_string(),
            last_req: Arc::new(Mutex::new(Instant::now() - MB_MIN_INTERVAL)),
        }
    }

    async fn get(&self, url: &str) -> Result<Value, String> {
        let wait = {
            let mut last = self.last_req.lock().unwrap();
            let wait = MB_MIN_INTERVAL.saturating_sub(last.elapsed());
            *last = Instant::now();
            wait
        };
        if wait > Duration::ZERO {
            tokio::time::sleep(wait).await;
        }
        let resp = self
            .http
            .get(url)
            .send()
            .await
            .map_err(|e| format!("musicbrainz http: {e}"))?;
        let status = resp.status();
        if status == reqwest::StatusCode::NOT_FOUND {
            return Ok(Value::Null);
        }
        let body = resp
            .text()
            .await
            .map_err(|e| format!("musicbrainz body: {e}"))?;
        serde_json::from_str(&body)
            .map_err(|_| format!("musicbrainz réponse non JSON (HTTP {status}): {body}"))
    }

    /// Recording entry by MBID (with artists, release-group, tags, ISRC, rating).
    pub async fn recording(&self, mbid: &str) -> Result<Value, String> {
        let url = format!(
            "{}/recording/{}?fmt=json&inc=artist-credits+release-groups+tags+isrcs+ratings",
            self.base,
            urlencode(mbid)
        );
        self.get(&url).await
    }

    /// Recording search by artist + title (fallback when no tagged MBID).
    pub async fn search(&self, artist: &str, title: &str) -> Result<Value, String> {
        let q = format!(
            "artist:\"{}\" AND recording:\"{}\"",
            artist.replace('"', ""),
            title.replace('"', "")
        );
        let url = format!(
            "{}/recording/?fmt=json&limit=3&query={}",
            self.base,
            urlencode(&q)
        );
        self.get(&url).await
    }

    /// Artist search by name (artist page #102): `artists` + score.
    pub async fn artist_search(&self, name: &str) -> Result<Value, String> {
        let q = format!("artist:\"{}\"", name.replace('"', ""));
        let url = format!(
            "{}/artist/?fmt=json&limit=5&query={}",
            self.base,
            urlencode(&q)
        );
        self.get(&url).await
    }

    /// Artist entry by MBID: tags, rating, relations, genres, aliases (#102).
    pub async fn artist(&self, mbid: &str) -> Result<Value, String> {
        let url = format!(
            "{}/artist/{}?fmt=json&inc=artist-rels+tags+ratings+genres+aliases",
            self.base,
            urlencode(mbid)
        );
        self.get(&url).await
    }

    /// Release-groups of an artist (discography #102), albums only.
    pub async fn release_groups(&self, mbid: &str) -> Result<Value, String> {
        let url = format!(
            "{}/release-group/?artist={}&fmt=json&limit=50&type=album",
            self.base,
            urlencode(mbid)
        );
        self.get(&url).await
    }

    /// Artists sharing a tag (similar #102) — the requested name
    /// filtering is done by the caller.
    pub async fn artists_by_tag(&self, tag: &str) -> Result<Value, String> {
        let q = format!("tag:\"{}\" AND type:group", tag.replace('"', ""));
        let url = format!(
            "{}/artist/?fmt=json&limit=12&query={}",
            self.base,
            urlencode(&q)
        );
        self.get(&url).await
    }

    /// "Clean" entry for the UI, extracted from the raw WS2 response.
    pub fn summarize(v: &Value) -> Value {
        if v.is_null() {
            return Value::Null;
        }
        // either a direct recording, or the first result of a search
        let rec = if v.get("recordings").is_some() {
            v.get("recordings").and_then(|r| r.get(0)).cloned()
        } else {
            Some(v.clone())
        };
        let Some(r) = rec else { return Value::Null };
        let artist = r
            .get("artist-credit")
            .and_then(|c| c.get(0))
            .and_then(|a| a.get("name"))
            .and_then(|n| n.as_str())
            .unwrap_or("")
            .to_string();
        let rg = r.get("release-group");
        let release = rg
            .and_then(|g| g.get("title"))
            .and_then(|t| t.as_str())
            .unwrap_or("")
            .to_string();
        let date = rg
            .and_then(|g| g.get("first-release-date"))
            .and_then(|d| d.as_str())
            .unwrap_or("")
            .to_string();
        let label = rg
            .and_then(|g| g.get("label-info"))
            .and_then(|l| l.get(0))
            .and_then(|li| li.get("label"))
            .and_then(|l| l.get("name"))
            .and_then(|n| n.as_str())
            .unwrap_or("")
            .to_string();
        let tags: Vec<String> = r
            .get("tags")
            .and_then(|t| t.as_array())
            .map(|a| {
                a.iter()
                    .filter_map(|t| t.get("name").and_then(|n| n.as_str()))
                    .map(str::to_string)
                    .collect()
            })
            .unwrap_or_default();
        let isrcs: Vec<String> = r
            .get("isrcs")
            .and_then(|t| t.as_array())
            .map(|a| {
                a.iter()
                    .filter_map(|i| i.as_str())
                    .map(str::to_string)
                    .collect()
            })
            .unwrap_or_default();
        let rating = r.get("rating").and_then(|x| x.get("value")).cloned();
        let rating_count = r.get("rating-count").cloned();
        json!({
            "mbid": r.get("id").cloned().unwrap_or(Value::Null),
            "title": r.get("title").cloned().unwrap_or(Value::Null),
            "artist": artist,
            "release": release,
            "release_date": date,
            "label": label,
            "length_ms": r.get("length").cloned().unwrap_or(Value::Null),
            "tags": tags,
            "isrcs": isrcs,
            "rating": rating,
            "rating_count": rating_count,
            "url": r.get("id").and_then(|i| i.as_str()).map(|i| format!("https://musicbrainz.org/recording/{i}")),
        })
    }
}

/// MusicBrainz cache (track_id → (ts, entry)) + shared client.
pub struct MbCache {
    pub client: MbClient,
    pub map: Mutex<std::collections::HashMap<String, (i64, Value)>>,
}

impl MbCache {
    pub fn new(cfg: &MusicBrainzSettings) -> Self {
        MbCache {
            client: MbClient::new(cfg),
            map: Mutex::new(std::collections::HashMap::new()),
        }
    }

    /// Recording entry for a track: tagged MBID first, otherwise search
    /// artist+title, otherwise `null`. Result cached 10 min.
    pub async fn ficha(&self, t: &Track) -> Value {
        let now = chrono::Utc::now().timestamp();
        if let Some((ts, v)) = self.map.lock().unwrap().get(&t.id) {
            if now - *ts < MB_CACHE_TTL_SECS {
                return v.clone();
            }
        }
        let raw = if let Some(mbid) = &t.mb_track_id {
            match self.client.recording(mbid).await {
                Ok(v) if !v.is_null() => v,
                _ => match self.client.search(&t.artist, &t.title).await {
                    Ok(v) => v,
                    Err(e) => {
                        tracing::warn!("musicbrainz search: {e}");
                        Value::Null
                    }
                },
            }
        } else {
            match self.client.search(&t.artist, &t.title).await {
                Ok(v) => v,
                Err(e) => {
                    tracing::warn!("musicbrainz search: {e}");
                    Value::Null
                }
            }
        };
        let sum = MbClient::summarize(&raw);
        self.map
            .lock()
            .unwrap()
            .insert(t.id.clone(), (now, sum.clone()));
        sum
    }
}

// ---------- background task: now-playing + scrobble ----------

struct ScrobbleState {
    track_id: String,
    /// Last.fm threshold reached and scrobbled.
    scrobbled: bool,
    /// ListenBrainz threshold reached and sent (#108).
    lb_done: bool,
}

/// Background task: on each track change, `track.updateNowPlaying` (Last.fm)
/// ; when the position passes the threshold, `track.scrobble` (Last.fm) and/or
/// `submit-listens` (ListenBrainz #108) — once per track and per service.
pub fn spawn_scrobbler(state: AppState) {
    tokio::spawn(async move {
        let mut current: Option<ScrobbleState> = None;
        let mut ticker = tokio::time::interval(Duration::from_secs(5));
        ticker.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Delay);
        loop {
            ticker.tick().await;
            let (lf_cfg, lf_on, lb_cfg, lb_on) = {
                let s = state.settings.read().unwrap();
                (
                    s.lastfm.clone(),
                    s.lastfm.enabled,
                    s.listenbrainz.clone(),
                    s.listenbrainz.enabled,
                )
            };
            let lf_ready = lf_on
                && !lf_cfg.api_key.is_empty()
                && !lf_cfg.shared_secret.is_empty()
                && !lf_cfg.session_key.is_empty();
            let lb_ready = lb_on && !lb_cfg.user_token.trim().is_empty();
            if !lf_ready && !lb_ready {
                current = None;
                continue;
            }
            let st = state.engine.state();
            let cur = match &st.current {
                Some(t) if st.status == PlayStatus::Playing || st.status == PlayStatus::Paused => {
                    Some(t.clone())
                }
                _ => None,
            };
            let Some(t) = cur else {
                current = None;
                continue;
            };
            match &current {
                Some(c) if c.track_id == t.id => {
                    // same track: scrobble at the threshold, once per service
                    let need_lf = lf_ready && !c.scrobbled;
                    let need_lb = lb_ready && !c.lb_done;
                    if let Some(thr) = t.duration_secs.and_then(scrobble_threshold) {
                        if st.position_secs >= thr {
                            let ts =
                                chrono::Utc::now().timestamp() - st.position_secs.round() as i64;
                            if need_lf {
                                let client = LastfmClient::new(lf_cfg.clone());
                                match client.scrobble(&t, ts).await {
                                    Ok(_) => {
                                        tracing::info!(
                                            "lastfm scrobble: {} — {}",
                                            t.artist,
                                            t.title
                                        )
                                    }
                                    Err(e) => tracing::warn!("lastfm scrobble: {e}"),
                                }
                            }
                            if need_lb {
                                let client = crate::listenbrainz::ListenBrainzClient::new(&lb_cfg);
                                match client.submit_listen(&t, ts).await {
                                    Ok(_) => {
                                        tracing::info!(
                                            "listenbrainz listen: {} — {}",
                                            t.artist,
                                            t.title
                                        )
                                    }
                                    Err(e) => tracing::warn!("listenbrainz listen: {e}"),
                                }
                            }
                            if let Some(c) = &mut current {
                                if c.track_id == t.id {
                                    c.scrobbled = true;
                                    c.lb_done = true;
                                }
                            }
                        }
                    }
                }
                _ => {
                    // new track: Last.fm now-playing
                    if lf_ready {
                        let client = LastfmClient::new(lf_cfg.clone());
                        match client.now_playing(&t).await {
                            Ok(_) => {
                                tracing::info!("lastfm now-playing: {} — {}", t.artist, t.title)
                            }
                            Err(e) => tracing::warn!("lastfm now-playing: {e}"),
                        }
                    }
                    current = Some(ScrobbleState {
                        track_id: t.id.clone(),
                        scrobbled: false,
                        lb_done: false,
                    });
                }
            }
        }
    });
}

/// Extracts the current Last.fm settings (for the handlers).
pub fn lastfm_cfg(s: &AppState) -> LastfmSettings {
    s.settings.read().unwrap().lastfm.clone()
}

/// Is MusicBrainz enabled?
pub fn mb_enabled(s: &AppState) -> bool {
    s.settings.read().unwrap().musicbrainz.enabled
}

/// Current MusicBrainz config.
pub fn mb_cfg(s: &AppState) -> MusicBrainzSettings {
    s.settings.read().unwrap().musicbrainz.clone()
}

/// Builds (or updates) the state's MusicBrainz cache.
pub fn mb_cache(s: &AppState) -> Arc<MbCache> {
    let mut guard = s.mb_cache.lock().unwrap();
    if guard.is_none() {
        *guard = Some(Arc::new(MbCache::new(&mb_cfg(s))));
    }
    guard.clone().unwrap()
}

/// Invalidates the MusicBrainz cache (e.g. after a URL change in settings).
pub fn mb_cache_reset(s: &AppState) {
    *s.mb_cache.lock().unwrap() = None;
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn api_sig_reference() {
        // hand-computed vector: md5("api_keyKmethodMsecretS")
        let mut p = BTreeMap::new();
        p.insert("method".to_string(), "M".to_string());
        p.insert("api_key".to_string(), "K".to_string());
        // `format` is excluded from the signature
        p.insert("format".to_string(), "json".to_string());
        let sig = api_sig("S", &p);
        use md5::{Digest, Md5};
        let mut h = Md5::new();
        h.update(b"api_keyK");
        h.update(b"methodM");
        h.update(b"S");
        assert_eq!(sig, format!("{:x}", h.finalize()));
        assert_eq!(sig.len(), 32);
    }

    #[test]
    fn seuil_scrobble_regles_lastfm() {
        assert_eq!(scrobble_threshold(20.0), None); // < 30 s: never
        assert_eq!(scrobble_threshold(30.0), None);
        assert_eq!(scrobble_threshold(60.0), Some(30.0)); // half
        assert_eq!(scrobble_threshold(600.0), Some(240.0)); // cap 4 min
        assert_eq!(scrobble_threshold(480.0), Some(240.0));
    }

    #[test]
    fn urlencode_basique() {
        assert_eq!(urlencode("a b&c=d"), "a%20b%26c%3Dd");
        assert_eq!(urlencode("abc-_.~"), "abc-_.~");
    }

    #[test]
    fn mb_summarize_recording_et_recherche() {
        let rec = json!({
            "id": "mbid-1",
            "title": "Airbag",
            "length": "287000",
            "artist-credit": [{"name": "Radiohead"}],
            "release-group": {
                "title": "OK Computer",
                "first-release-date": "1997-06-16",
                "label-info": [{"label": {"name": "Parlophone"}}]
            },
            "tags": [{"name": "rock"}, {"name": "alternative"}],
            "isrcs": ["GBAYE9700038"],
            "rating": {"value": 4.5},
            "rating-count": 1234
        });
        let s = MbClient::summarize(&rec);
        assert_eq!(s["artist"], "Radiohead");
        assert_eq!(s["release"], "OK Computer");
        assert_eq!(s["label"], "Parlophone");
        assert_eq!(s["isrcs"][0], "GBAYE9700038");
        assert_eq!(s["tags"].as_array().unwrap().len(), 2);
        // search envelope: first element kept
        let search = json!({"recordings": [rec.clone()]});
        let s2 = MbClient::summarize(&search);
        assert_eq!(s2["mbid"], "mbid-1");
        assert!(MbClient::summarize(&Value::Null).is_null());
    }
}
