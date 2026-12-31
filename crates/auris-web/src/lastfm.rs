//! External integrations — #26: Last.fm scrobble + MusicBrainz record.
//!
//! - Last.fm: signed API (md5 of sorted `key+value` + secret). Flow
//!   `auth.getToken` → web authorization → `auth.getSession`, then
//!   `track.updateNowPlaying` at the start of each track and `track.scrobble`
//!   when the track has been played for more than half its duration (or 4 min,
//!   whichever is shorter; minimum duration 30 s, Last.fm rules).
//! - MusicBrainz ([`musicbrainz`]): the recording entry enriches
//!   `GET /api/infos/{id}` (10 min cache).

use std::collections::BTreeMap;
use std::time::Duration;

use auris_core::{LastfmSettings, PlayStatus, RwLockExt, Track};
use serde_json::Value;

use crate::AppState;

mod musicbrainz;

pub use musicbrainz::*;

const LASTFM_API_DEFAULT: &str = "https://ws.audioscrobbler.com/2.0/";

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
                let s = state.settings.read_or_recover();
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
                    if let Some(thr) = t.duration_secs.and_then(scrobble_threshold)
                        && st.position_secs >= thr
                    {
                        let ts = chrono::Utc::now().timestamp() - st.position_secs.round() as i64;
                        if need_lf {
                            let client = LastfmClient::new(lf_cfg.clone());
                            match client.scrobble(&t, ts).await {
                                Ok(_) => {
                                    tracing::info!("lastfm scrobble: {} — {}", t.artist, t.title)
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
                        if let Some(c) = &mut current
                            && c.track_id == t.id
                        {
                            c.scrobbled = true;
                            c.lb_done = true;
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
    s.settings.read_or_recover().lastfm.clone()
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
}
