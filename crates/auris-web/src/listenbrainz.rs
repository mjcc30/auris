//! ListenBrainz — scrobble vers le serveur public ou une instance auto-hébergée (#108).
//!
//! API : `POST {base}/1/submit-listens` avec `Authorization: Token <user_token>`,
//! body `{ "listen_type": "single", "payload": [{ "track_metadata": …, "listened_at": … }] }`.
//! Validation du token : `GET {base}/1/validate-token`.

use std::time::Duration;

use auris_core::settings::ListenBrainzSettings;
use auris_core::Track;
use serde_json::{json, Value};

use crate::AppState;

pub const LB_API_DEFAULT: &str = "https://api.listenbrainz.org";

pub struct ListenBrainzClient {
    http: reqwest::Client,
    base_url: String,
    token: String,
}

impl ListenBrainzClient {
    pub fn new(cfg: &ListenBrainzSettings) -> Self {
        let http = reqwest::Client::builder()
            .timeout(Duration::from_secs(15))
            .build()
            .unwrap_or_else(|_| reqwest::Client::new());
        ListenBrainzClient {
            http,
            base_url: cfg
                .base_url
                .clone()
                .filter(|u| !u.trim().is_empty())
                .unwrap_or_else(|| LB_API_DEFAULT.into())
                .trim_end_matches('/')
                .to_string(),
            token: cfg.user_token.trim().to_string(),
        }
    }

    /// Envoie un « listen » (scrobble) pour la piste à `listened_at` (epoch s).
    pub async fn submit_listen(&self, t: &Track, listened_at: i64) -> Result<Value, String> {
        let mut meta = json!({
            "artist_name": t.artist,
            "track_name": t.title,
        });
        if !t.album.is_empty() && t.album != "Album inconnu" {
            meta["release_name"] = json!(t.album);
        }
        let mut additional = serde_json::Map::new();
        if let Some(d) = t.duration_secs {
            additional.insert("duration_ms".into(), json!((d * 1000.0).round() as i64));
        }
        if let Some(m) = &t.mb_track_id {
            additional.insert("recording_mbid".into(), json!(m));
        }
        if !additional.is_empty() {
            meta["additional_info"] = Value::Object(additional);
        }
        let body = json!({
            "listen_type": "single",
            "payload": [{ "track_metadata": meta, "listened_at": listened_at }],
        });
        let resp = self
            .http
            .post(format!("{}/1/submit-listens", self.base_url))
            .header("Authorization", format!("Token {}", self.token))
            .json(&body)
            .send()
            .await
            .map_err(|e| format!("listenbrainz http: {e}"))?;
        let status = resp.status();
        let text = resp
            .text()
            .await
            .map_err(|e| format!("listenbrainz body: {e}"))?;
        if !status.is_success() {
            return Err(format!("listenbrainz HTTP {status}: {text}"));
        }
        serde_json::from_str(&text)
            .map_err(|_| format!("listenbrainz réponse non JSON (HTTP {status}): {text}"))
    }

    /// Valide le token ; renvoie le nom d'utilisateur si valide.
    pub async fn validate_token(&self) -> Result<String, String> {
        let resp = self
            .http
            .get(format!("{}/1/validate-token", self.base_url))
            .header("Authorization", format!("Token {}", self.token))
            .send()
            .await
            .map_err(|e| format!("listenbrainz http: {e}"))?;
        let status = resp.status();
        let text = resp
            .text()
            .await
            .map_err(|e| format!("listenbrainz body: {e}"))?;
        if !status.is_success() {
            return Err(format!("listenbrainz HTTP {status}: {text}"));
        }
        let v: Value =
            serde_json::from_str(&text).map_err(|_| format!("réponse non JSON: {text}"))?;
        if v.get("valid").and_then(|b| b.as_bool()) == Some(true) {
            Ok(v.get("user_name")
                .and_then(|u| u.as_str())
                .unwrap_or("")
                .to_string())
        } else {
            Err("token invalide".into())
        }
    }
}

/// Extrait les réglages ListenBrainz courants (pour les handlers).
pub fn lb_cfg(s: &AppState) -> ListenBrainzSettings {
    s.settings.read().unwrap().listenbrainz.clone()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn base_url_defaut_et_sans_slash_final() {
        let c = ListenBrainzClient::new(&ListenBrainzSettings::default());
        assert_eq!(c.base_url, LB_API_DEFAULT);
        let c = ListenBrainzClient::new(&ListenBrainzSettings {
            base_url: Some("https://lb.example.tld/".into()),
            ..Default::default()
        });
        assert_eq!(c.base_url, "https://lb.example.tld");
    }
}
