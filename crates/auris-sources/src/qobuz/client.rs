//! Qobuz HTTP client: session, authenticated calls and stream URL signing.

use std::sync::Mutex;

use auris_core::{AudioFormat, AurisError, Result};
use md5::{Digest, Md5};
use serde_json::Value;

use super::{get_f64, get_str, get_u64};

/// Qobuz format requested according to the quality setting.
pub(super) fn format_id_for(quality: &str) -> u32 {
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
/// Qobuz HTTP client (blocking, like the other network sources).
#[derive(Clone)]
pub(super) struct QobuzClient {
    pub(super) api_base: String,
    pub(super) app_id: String,
    pub(super) app_secret: String,
    pub(super) user: String,
    pub(super) password: String,
    pub(super) format_id: u32,
    /// (user_auth_token, user_id) cached after login.
    pub(super) session: std::sync::Arc<Mutex<Option<(String, String)>>>,
    /// True when the session comes from a pasted user_auth_token (#289):
    /// no user/password login is possible, so a rejected token is a hard
    /// error (the user must paste a fresh token), not a re-login.
    pub(super) preset_token: bool,
}

impl QobuzClient {
    pub(super) fn new(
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
    pub(super) fn with_token(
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

    pub(super) fn ensure_session(&self) -> Result<(String, String)> {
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
    pub(super) fn get(&self, path: &str, params: &[(&str, String)]) -> Result<Value> {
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
    pub(super) fn track_url(&self, track_id: &str) -> Result<(String, Option<AudioFormat>)> {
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

#[cfg(test)]
mod tests {
    use super::*;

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
}
