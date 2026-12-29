//! Tidal HTTP client: authenticated calls, token refresh and stream URL.

use auris_core::{AudioFormat, AurisError, MutexExt, Result};
use serde_json::Value;

use super::json::{b64_decode, get_str, get_u64, user_id_from_jwt};
use super::quality::{format_for_quality, immersive_audio_param, playback_quality};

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

/// Refresh context of the OAuth session (#290): where the session file lives
/// and which provider endpoints to call to renew an expired access token.
#[derive(Clone)]
pub(super) struct RefreshCtx {
    pub(super) session_path: std::path::PathBuf,
    pub(super) client_id: String,
    pub(super) token_url: String,
}

/// Client HTTP Tidal (blocking).
#[derive(Clone)]
pub(super) struct TidalClient {
    pub(super) api_base: String,
    pub(super) token: std::sync::Arc<std::sync::Mutex<String>>,
    session_id: String,
    quality: &'static str,
    /// Raw quality setting, kept for `immersive_audio_param` (#290 Atmos).
    quality_setting: String,
    user_id: std::sync::Arc<std::sync::Mutex<Option<String>>>,
    /// Cached `/sessions` answer (userId + countryCode for /pages/*).
    me: std::sync::Arc<std::sync::Mutex<Option<Value>>>,
    /// Auto-renewal context (#290), present when the token comes from the
    /// OAuth session file.
    pub(super) refresh: Option<RefreshCtx>,
}

impl TidalClient {
    pub(super) fn new(api_base: &str, token: &str, session_id: &str, quality: &str) -> Self {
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
    pub(super) fn get(&self, path: &str, params: &[(&str, String)]) -> Result<Value> {
        let base = self.api_base.clone();
        self.request(&base, path, params)
    }

    /// v2 API base derived from the v1 one (`api.tidal.com/v2`) — #514.
    pub(super) fn v2_base(&self) -> String {
        let replaced = self.api_base.replacen("/v1", "/v2", 1);
        if replaced != self.api_base {
            replaced
        } else {
            format!("{}/v2", self.api_base)
        }
    }

    /// Authenticated GET on the v2 API (home feed, activity, my-collection) — #514.
    pub(super) fn get_v2(&self, path: &str, params: &[(&str, String)]) -> Result<Value> {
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
    pub(super) fn user_id(&self) -> Result<String> {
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
    pub(super) fn country_code(&self) -> String {
        self.me()
            .ok()
            .and_then(|b| get_str(&b, "countryCode"))
            .unwrap_or_else(|| "US".into())
    }

    /// Stream URL of a track: base64 manifest of playbackinfopostpaywall,
    /// directly playable when `encryptionKey` is empty.
    pub(super) fn track_url(&self, track_id: &str) -> Result<(String, Option<AudioFormat>)> {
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
