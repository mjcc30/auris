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
use std::net::{IpAddr, Ipv4Addr};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use auris_core::{AurisError, MutexExt, Source, SourceKind, contain_async};
use auris_sources::oauth as flow;
use axum::{
    Json, Router,
    extract::{Path, State},
    routing::{get, post},
};
use serde::Serialize;

use crate::{ApiResult, AppState};

pub(crate) fn router() -> Router<AppState> {
    Router::new()
        .route("/api/sources/{id}/oauth/start", post(start_oauth))
        .route("/api/sources/{id}/oauth/status", get(oauth_status))
        .route("/api/sources/{id}/oauth/logout", post(oauth_logout))
        .route("/api/sources/{id}/oauth/token", post(save_token))
}

/// How long the loopback listener waits for the browser redirect.
const CALLBACK_TIMEOUT: Duration = Duration::from_secs(10 * 60);

/// OAuth endpoints of a source kind.
struct ProviderCfg {
    client_id: String,
    authorize_endpoint: String,
    token_url: String,
    scope: Option<String>,
    /// Host advertised in the redirect_uri (default loopback, #512).
    redirect_host: String,
    /// Fixed port of the loopback listener (#512).
    redirect_port: u16,
}

/// Resolves the OAuth provider config of a source (Tidal for now, #290).
fn provider_for(src: &Source) -> Result<ProviderCfg, AurisError> {
    match &src.kind {
        SourceKind::Tidal {
            client_id,
            auth_base,
            token_url,
            oauth_redirect_host,
            oauth_port,
            oauth_scope,
            ..
        } => {
            let auth_base = auth_base
                .clone()
                .unwrap_or_else(|| flow::DEFAULT_TIDAL_AUTH_BASE.to_string());
            Ok(ProviderCfg {
                client_id: client_id.clone().ok_or_else(flow::missing_client_id)?,
                authorize_endpoint: format!("{}/authorize", auth_base.trim_end_matches('/')),
                token_url: token_url
                    .clone()
                    .unwrap_or_else(|| flow::DEFAULT_TIDAL_TOKEN_URL.to_string()),
                scope: Some(
                    oauth_scope
                        .clone()
                        .unwrap_or_else(|| flow::DEFAULT_TIDAL_SCOPE.to_string()),
                ),
                redirect_host: oauth_redirect_host
                    .clone()
                    .unwrap_or_else(|| flow::DEFAULT_TIDAL_REDIRECT_HOST.to_string()),
                redirect_port: oauth_port.unwrap_or(flow::DEFAULT_TIDAL_OAUTH_PORT),
            })
        }
        SourceKind::Qobuz { .. } => Err(AurisError::other(format!(
            "oauth: Qobuz ne propose pas de redirection OAuth publique (API partenaire) — collez un user_auth_token via POST /api/sources/{}/oauth/token (#289)",
            src.id
        ))),
        _ => Err(AurisError::other(format!(
            "oauth: la source '{}' n'a pas de flux OAuth (Tidal uniquement, #290)",
            src.id
        ))),
    }
}

/// Shared hub of pending OAuth flows: per source id, the task waiting for the
/// browser redirect (it holds the loopback listener).
pub struct OAuthHub {
    pending: Mutex<HashMap<String, tokio::task::JoinHandle<()>>>,
}

impl OAuthHub {
    pub fn new() -> Arc<Self> {
        Arc::new(OAuthHub {
            pending: Mutex::new(HashMap::new()),
        })
    }

    /// Stops the pending flow of `id` and waits until its listener is
    /// dropped, so a new flow can bind the same fixed redirect port.
    async fn cancel(&self, id: &str) {
        let task = self.pending.lock_or_recover().remove(id);
        if let Some(task) = task {
            task.abort();
            let _ = task.await;
        }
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
    // Every interface: LAN browser, published Docker port.
    start_flow(s, id, Ipv4Addr::UNSPECIFIED.into()).await
}

/// `start_oauth` with the listening address chosen by the caller: tests pass
/// 127.0.0.1 (#706).
async fn start_flow(s: AppState, id: String, listen: IpAddr) -> ApiResult<Json<StartResponse>> {
    let src = s
        .sources
        .get(&id)
        .ok_or_else(|| AurisError::SourceNotFound(id.clone()))?;
    let provider = provider_for(&src)?;

    // #512 — advertise the configured redirect host (loopback by default):
    // Tidal rejects non-registered redirect URIs with error 1005.
    s.oauth.cancel(&id).await;
    let loopback = flow::Loopback::bind_on_port(
        listen,
        &provider.redirect_host,
        Some(provider.redirect_port),
    )
    .await
    .map_err(|e| {
        AurisError::other(format!(
            "oauth: port {} indisponible ({e}) — libérez-le ou changez oauth_port ; la redirect_uri de l'app Tidal doit être http://{}:{}/callback",
            provider.redirect_port, provider.redirect_host, provider.redirect_port
        ))
    })?;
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

    // Background task: wait for the redirect, exchange the code, persist the
    // session (0600) and rebuild the source backend so it picks the token up.
    let hub = s.oauth.clone();
    let sources = s.sources.clone();
    let data_dir = s.data_dir.clone();
    let source_id = id.clone();
    let (client_id, token_url, callback_uri) =
        (provider.client_id, provider.token_url, redirect_uri.clone());
    // Locked across the spawn so the task's final remove() runs after the insert.
    let mut pending = s.oauth.pending.lock_or_recover();
    let task = tokio::spawn(async move {
        let result = contain_async(async {
            let params = loopback.wait_for_callback(&state, CALLBACK_TIMEOUT).await?;
            let client = reqwest::Client::new();
            let form = flow::token_form(&client_id, &params.code, &callback_uri, &verifier);
            let tokens = flow::exchange_code(&client, &token_url, &form).await?;
            let path = flow::session_path(&data_dir, &source_id)?;
            flow::save_session(&path, &tokens)?;
            if let Some(src) = sources.get(&source_id) {
                sources.update(src)?; // rebuild backend with the session token
            }
            Ok::<(), AurisError>(())
        })
        .await
        .unwrap_or_else(Err);
        hub.pending.lock_or_recover().remove(&source_id);
        match result {
            Ok(()) => tracing::info!("oauth: source {source_id} connectée (session locale)"),
            Err(e) => tracing::warn!("oauth: échec connexion source {source_id}: {e}"),
        }
    });
    pending.insert(id, task);
    drop(pending);

    Ok(Json(StartResponse {
        authorize_url,
        redirect_uri,
        port,
    }))
}

/// Body of `POST /api/sources/{id}/oauth/token` (#289 Qobuz, #540 Tidal).
#[derive(serde::Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TokenBody {
    /// Qobuz pasted `user_auth_token` (#289).
    #[serde(default)]
    pub user_auth_token: Option<String>,
    /// Tidal pasted Bearer access token (#540).
    #[serde(default)]
    pub access_token: Option<String>,
    /// Tidal pasted refresh token (#540, optional — enables auto-renewal #290).
    #[serde(default)]
    pub refresh_token: Option<String>,
    #[serde(default)]
    pub app_id: Option<String>,
    #[serde(default)]
    pub app_secret: Option<String>,
}

/// `POST /api/sources/{id}/oauth/token` — paste-token login for sources whose
/// OAuth redirect flow is unusable: Qobuz has no public redirect at all (#289),
/// Tidal's loopback redirect can be blocked (popup, unregistered redirect_uri
/// -> error 1005, unreachable port; #540). The token is validated against the
/// provider API before being persisted (0600, local only), then the source
/// backend is rebuilt so it picks the token up.
pub async fn save_token(
    State(s): State<AppState>,
    Path(id): Path<String>,
    Json(body): Json<TokenBody>,
) -> ApiResult<Json<serde_json::Value>> {
    let src = s
        .sources
        .get(&id)
        .ok_or_else(|| AurisError::SourceNotFound(id.clone()))?;
    let (session, user) = match &src.kind {
        SourceKind::Qobuz { api_base, .. } => validate_qobuz_token(&body, api_base.clone()).await?,
        SourceKind::Tidal {
            api_base,
            client_id,
            ..
        } => validate_tidal_token(&body, api_base.clone(), client_id.clone()).await?,
        _ => {
            return Err(AurisError::other(format!(
                "oauth/token: la source '{id}' n'accepte pas de token collé (Qobuz #289, Tidal #540 uniquement)"
            ))
            .into());
        }
    };
    let path = flow::session_path(&s.data_dir, &id)?;
    flow::save_session(&path, &session)?;
    if let Some(src) = s.sources.get(&id) {
        s.sources.update(src)?; // rebuild backend with the pasted token
    }
    Ok(Json(serde_json::json!({
        "connected": true,
        "user": user,
    })))
}

/// Qobuz (#289): the user pastes the `user_auth_token` of their play.qobuz.com
/// session (devtools -> Network -> `X-User-Auth-Token` header of an api.json
/// call). Validated against `GET {api_base}/user/get`. The email/password form
/// stays available as a fallback for accounts that have a password.
async fn validate_qobuz_token(
    body: &TokenBody,
    api_base: Option<String>,
) -> ApiResult<(flow::OAuthTokens, Option<String>)> {
    let api_base = api_base.unwrap_or_else(|| auris_sources::qobuz::DEFAULT_API_BASE.to_string());
    let token = body.user_auth_token.clone().unwrap_or_default();
    let token = token.trim().to_string();
    if token.is_empty() || token.len() > 512 {
        return Err(AurisError::other("oauth/token: user_auth_token vide ou trop long").into());
    }
    let app_id = body
        .app_id
        .clone()
        .filter(|x| !x.trim().is_empty())
        .unwrap_or_else(|| auris_sources::qobuz::DEFAULT_APP_ID.to_string());
    let app_secret = body.app_secret.clone().unwrap_or_default();

    // Validate the token against the Qobuz API before persisting it.
    let client = reqwest::Client::new();
    let resp = client
        .get(format!("{}/user/get", api_base.trim_end_matches('/')))
        .header("X-App-Id", &app_id)
        .header("X-App-Secret", &app_secret)
        .header("X-User-Auth-Token", &token)
        .send()
        .await
        .map_err(|e| AurisError::other(format!("oauth/token: validation Qobuz: {e}")))?;
    let status = resp.status();
    let body_json: serde_json::Value = resp
        .json()
        .await
        .map_err(|e| AurisError::other(format!("oauth/token: réponse Qobuz illisible: {e}")))?;
    if !status.is_success() {
        return Err(AurisError::other(format!(
            "oauth/token: token refusé par Qobuz (HTTP {status}) — reconnectez-vous sur play.qobuz.com et copiez un nouveau token"
        )).into());
    }
    let user = body_json
        .get("credential")
        .and_then(|c| c.get("email"))
        .and_then(|e| e.as_str())
        .map(|s| s.to_string())
        .or_else(|| {
            body_json
                .get("id")
                .and_then(|i| i.as_str())
                .map(|s| s.to_string())
        });

    let session = flow::OAuthTokens {
        access_token: String::new(),
        refresh_token: None,
        token_type: String::new(),
        expires_in: None,
        scope: None,
        obtained_at: flow::now_epoch(),
        qobuz_user_auth_token: Some(token),
        qobuz_app_id: body.app_id.clone().filter(|x| !x.trim().is_empty()),
        qobuz_app_secret: body.app_secret.clone().filter(|x| !x.trim().is_empty()),
    };
    Ok((session, user))
}

/// Tidal (#540): paste the Bearer `access_token` (and optionally the
/// `refresh_token`) of a tidal.com session — devtools -> Network -> header
/// `Authorization: Bearer …` of an api.tidal.com call. Validated against
/// `GET {api_base}/sessions` (the v1 API has no `/users/me`); no display name
/// is returned. The refresh token is kept only when the source has a
/// client_id, otherwise auto-renewal could not run (#290).
async fn validate_tidal_token(
    body: &TokenBody,
    api_base: Option<String>,
    client_id: Option<String>,
) -> ApiResult<(flow::OAuthTokens, Option<String>)> {
    let api_base = api_base.unwrap_or_else(|| auris_sources::tidal::DEFAULT_API_BASE.to_string());
    let access = body.access_token.clone().unwrap_or_default();
    let access = access.trim().to_string();
    if access.is_empty() || access.len() > 4096 {
        return Err(AurisError::other("oauth/token: access_token vide ou trop long").into());
    }
    let refresh = body
        .refresh_token
        .clone()
        .map(|r| r.trim().to_string())
        .filter(|r| !r.is_empty() && client_id.is_some());

    // Validate the token against the Tidal API before persisting it.
    let client = reqwest::Client::new();
    let base = api_base.trim_end_matches('/');
    let resp = client
        .get(format!("{base}/sessions"))
        .bearer_auth(&access)
        .send()
        .await
        .map_err(|e| AurisError::other(format!("oauth/token: validation Tidal: {e}")))?;
    let status = resp.status();
    if !status.is_success() {
        return Err(AurisError::other(format!(
            "oauth/token: token refusé par Tidal (HTTP {status}) — reconnectez-vous sur tidal.com et copiez un nouveau token"
        )).into());
    }

    let session = flow::OAuthTokens {
        access_token: access,
        refresh_token: refresh,
        token_type: "Bearer".to_string(),
        expires_in: None,
        scope: None,
        obtained_at: flow::now_epoch(),
        qobuz_user_auth_token: None,
        qobuz_app_id: None,
        qobuz_app_secret: None,
    };
    Ok((session, None))
}

/// Status payload of `GET /api/sources/{id}/oauth/status` (#290): `expired`
/// drives the « Reconnecter » button, `canRefresh` tells whether the backend
/// can renew the token by itself (refresh_token grant).
fn status_json(
    session: Option<&flow::OAuthTokens>,
    legacy_token: bool,
    pending: bool,
    now: u64,
) -> serde_json::Value {
    let (connected, expires_at, expired, can_refresh) = match (session, legacy_token) {
        (Some(t), _) => (
            true,
            t.expires_at(),
            Some(t.is_expired(now, 60)),
            t.can_refresh(),
        ),
        (None, true) => (true, None, Some(false), false),
        (None, false) => (false, None, None, false),
    };
    serde_json::json!({
        "connected": connected,
        "expiresAt": expires_at,
        "expired": expired,
        "canRefresh": can_refresh,
        "pending": pending,
    })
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
    let pending = s.oauth.pending.lock_or_recover().contains_key(&id);
    Json(status_json(
        session.as_ref(),
        legacy_token,
        pending,
        flow::now_epoch(),
    ))
}

/// `POST /api/sources/{id}/oauth/logout` — deletes the local session.
pub async fn oauth_logout(
    State(s): State<AppState>,
    Path(id): Path<String>,
) -> ApiResult<Json<serde_json::Value>> {
    // Stopped first: a sign-in in progress must not store a session after this.
    s.oauth.cancel(&id).await;
    let path = flow::session_path(&s.data_dir, &id)?;
    flow::remove_session(&path)?;
    if let Some(src) = s.sources.get(&id) {
        s.sources.update(src)?;
    }
    Ok(Json(serde_json::json!({ "connected": false })))
}

#[cfg(test)]
mod tests;
