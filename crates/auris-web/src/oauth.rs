//! OAuth 2.0 redirect login for account-based sources — #290 (Tidal), #289 (Qobuz).
//!
//! No email/password/token is ever typed into Auris (unlike the legacy forms):
//! the UI opens the provider's authorize URL in a browser (e.g. Google
//! sign-in, like Volumio), the provider redirects to a loopback listener,
//! and the code is exchanged with PKCE. Tokens live only in
//! `<data-dir>/oauth/<source-id>.json` (0600) — never in git nor config.toml.
//!
//! Routes:
//! - `POST /api/sources/{id}/oauth/start`  → `{ authorize_url, redirect_uri }`
//! - `GET  /api/sources/{id}/oauth/status` → `{ connected, expires_at, expired }`
//! - `POST /api/sources/{id}/oauth/logout` → deletes the local session

use std::collections::HashMap;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use auris_core::{AurisError, Source, SourceKind};
use auris_sources::oauth as flow;
use axum::{
    extract::{Path, State},
    Json,
};
use serde::Serialize;

use crate::{ApiResult, AppState};

/// How long the loopback listener waits for the browser redirect.
const CALLBACK_TIMEOUT: Duration = Duration::from_secs(10 * 60);

/// OAuth endpoints of a source kind.
struct ProviderCfg {
    client_id: String,
    authorize_endpoint: String,
    token_url: String,
    scope: Option<String>,
}

/// Resolves the OAuth provider config of a source (Tidal for now, #290).
fn provider_for(src: &Source) -> Result<ProviderCfg, AurisError> {
    match &src.kind {
        SourceKind::Tidal {
            client_id,
            auth_base,
            token_url,
            ..
        } => {
            let auth_base = auth_base
                .clone()
                .unwrap_or_else(|| flow::DEFAULT_TIDAL_AUTH_BASE.to_string());
            Ok(ProviderCfg {
                client_id: client_id
                    .clone()
                    .unwrap_or_else(|| flow::DEFAULT_TIDAL_CLIENT_ID.to_string()),
                authorize_endpoint: format!("{}/authorize", auth_base.trim_end_matches('/')),
                token_url: token_url
                    .clone()
                    .unwrap_or_else(|| flow::DEFAULT_TIDAL_TOKEN_URL.to_string()),
                scope: Some(flow::DEFAULT_TIDAL_SCOPE.to_string()),
            })
        }
        _ => Err(AurisError::other(format!(
            "oauth: la source '{}' n'a pas de flux OAuth (Tidal uniquement, #290)",
            src.id
        ))),
    }
}

/// An in-progress authorization flow (waiting for the browser redirect).
struct PendingFlow {
    client_id: String,
    token_url: String,
    verifier: String,
    redirect_uri: String,
}

/// Shared hub of pending OAuth flows (keyed by source id).
pub struct OAuthHub {
    pending: Mutex<HashMap<String, PendingFlow>>,
}

impl OAuthHub {
    pub fn new() -> Arc<Self> {
        Arc::new(OAuthHub {
            pending: Mutex::new(HashMap::new()),
        })
    }
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct StartResponse {
    pub authorize_url: String,
    pub redirect_uri: String,
    pub port: u16,
}

/// `POST /api/sources/{id}/oauth/start` — builds the authorize URL, binds the
/// loopback listener and arms the background exchange.
pub async fn start_oauth(
    State(s): State<AppState>,
    Path(id): Path<String>,
) -> ApiResult<Json<StartResponse>> {
    let src = s
        .sources
        .get(&id)
        .ok_or_else(|| AurisError::SourceNotFound(id.clone()))?;
    let provider = provider_for(&src)?;

    let loopback = flow::Loopback::bind()
        .await
        .map_err(|e| AurisError::other(format!("oauth: bind loopback: {e}")))?;
    let port = loopback.port;
    let redirect_uri = loopback.redirect_uri.clone();
    let state = flow::new_state();
    let verifier = flow::pkce_verifier();
    let challenge = flow::pkce_challenge(&verifier);
    let authorize_url = flow::build_authorize_url(
        &provider.authorize_endpoint,
        &provider.client_id,
        &redirect_uri,
        &state,
        &challenge,
        provider.scope.as_deref(),
        &[],
    )?;

    s.oauth.pending.lock().unwrap().insert(
        id.clone(),
        PendingFlow {
            client_id: provider.client_id.clone(),
            token_url: provider.token_url.clone(),
            verifier,
            redirect_uri: redirect_uri.clone(),
        },
    );

    // Background task: wait for the redirect, exchange the code, persist the
    // session (0600) and rebuild the source backend so it picks the token up.
    let hub = s.oauth.clone();
    let sources = s.sources.clone();
    let data_dir = s.data_dir.clone();
    let source_id = id.clone();
    tokio::spawn(async move {
        let result = async {
            let params = loopback.wait_for_callback(&state, CALLBACK_TIMEOUT).await?;
            let pending = hub.pending.lock().unwrap().get(&source_id).map(|p| {
                (
                    p.client_id.clone(),
                    p.token_url.clone(),
                    p.verifier.clone(),
                    p.redirect_uri.clone(),
                )
            });
            let (client_id, token_url, verifier, redirect_uri) = pending.ok_or_else(|| {
                AurisError::other("oauth: flux introuvable (redémarrez la connexion)")
            })?;
            let client = reqwest::Client::new();
            let form = flow::token_form(&client_id, &params.code, &redirect_uri, &verifier);
            let tokens = flow::exchange_code(&client, &token_url, &form).await?;
            let path = flow::session_path(&data_dir, &source_id)?;
            flow::save_session(&path, &tokens)?;
            if let Some(src) = sources.get(&source_id) {
                sources.update(src)?; // rebuild backend with the session token
            }
            Ok::<(), AurisError>(())
        }
        .await;
        hub.pending.lock().unwrap().remove(&source_id);
        match result {
            Ok(()) => tracing::info!("oauth: source {source_id} connectée (session locale)"),
            Err(e) => tracing::warn!("oauth: échec connexion source {source_id}: {e}"),
        }
    });

    Ok(Json(StartResponse {
        authorize_url,
        redirect_uri,
        port,
    }))
}

/// `GET /api/sources/{id}/oauth/status` — is a local session available?
pub async fn oauth_status(
    State(s): State<AppState>,
    Path(id): Path<String>,
) -> Json<serde_json::Value> {
    let src = s.sources.get(&id);
    let legacy_token = src
        .as_ref()
        .map(|x| match &x.kind {
            SourceKind::Tidal { token, .. } => token
                .as_ref()
                .map(|t| !t.trim().is_empty())
                .unwrap_or(false),
            _ => false,
        })
        .unwrap_or(false);
    let session = flow::session_path(&s.data_dir, &id)
        .ok()
        .and_then(|p| flow::load_session(&p).ok());
    let (connected, expires_at, expired) = match (&session, legacy_token) {
        (Some(t), _) => {
            let now = flow::now_epoch();
            (true, t.expires_at(), Some(t.is_expired(now, 60)))
        }
        (None, true) => (true, None, Some(false)),
        (None, false) => (false, None, None),
    };
    Json(serde_json::json!({
        "connected": connected,
        "expiresAt": expires_at,
        "expired": expired,
        "pending": s.oauth.pending.lock().unwrap().contains_key(&id),
    }))
}

/// `POST /api/sources/{id}/oauth/logout` — deletes the local session.
pub async fn oauth_logout(
    State(s): State<AppState>,
    Path(id): Path<String>,
) -> ApiResult<Json<serde_json::Value>> {
    s.oauth.pending.lock().unwrap().remove(&id);
    let path = flow::session_path(&s.data_dir, &id)?;
    flow::remove_session(&path)?;
    if let Some(src) = s.sources.get(&id) {
        s.sources.update(src)?;
    }
    Ok(Json(serde_json::json!({ "connected": false })))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tidal_source(
        client_id: Option<&str>,
        auth_base: Option<&str>,
        token_url: Option<&str>,
    ) -> Source {
        Source {
            id: "t1".into(),
            name: "Tidal".into(),
            kind: SourceKind::Tidal {
                token: None,
                session_id: None,
                quality: "lossless".into(),
                client_id: client_id.map(|s| s.to_string()),
                api_base: None,
                auth_base: auth_base.map(|s| s.to_string()),
                token_url: token_url.map(|s| s.to_string()),
            },
            enabled: true,
        }
    }

    #[test]
    fn provider_defaults() {
        let p = provider_for(&tidal_source(None, None, None)).unwrap();
        assert_eq!(p.client_id, flow::DEFAULT_TIDAL_CLIENT_ID);
        assert_eq!(p.authorize_endpoint, "https://login.tidal.com/authorize");
        assert_eq!(p.token_url, flow::DEFAULT_TIDAL_TOKEN_URL);
        assert_eq!(p.scope.as_deref(), Some(flow::DEFAULT_TIDAL_SCOPE));
    }

    #[test]
    fn provider_overrides() {
        let p = provider_for(&tidal_source(
            Some("MYID"),
            Some("http://127.0.0.1:9999/"),
            Some("http://127.0.0.1:9999/token"),
        ))
        .unwrap();
        assert_eq!(p.client_id, "MYID");
        assert_eq!(p.authorize_endpoint, "http://127.0.0.1:9999/authorize");
        assert_eq!(p.token_url, "http://127.0.0.1:9999/token");
    }

    #[test]
    fn provider_rejects_non_oauth_source() {
        let src = Source {
            id: "a".into(),
            name: "Archive".into(),
            kind: SourceKind::Archive,
            enabled: true,
        };
        assert!(provider_for(&src).is_err());
    }
}
