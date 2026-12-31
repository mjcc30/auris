//! Scrobbling routes: Last.fm authorization and test, ListenBrainz and
//! Discord tests (#26, #108, #115).

use axum::{Json, Router, extract::State, routing::post};
use serde::Deserialize;

use auris_core::AurisError;

use crate::{ApiError, ApiResult, AppState, discord, lastfm, listenbrainz};

pub(crate) fn router() -> Router<AppState> {
    Router::new()
        .route("/api/lastfm/test", post(post_lastfm_test))
        .route("/api/lastfm/token", post(post_lastfm_token))
        .route("/api/lastfm/session", post(post_lastfm_session))
        .route("/api/listenbrainz/test", post(post_listenbrainz_test))
        .route("/api/discord/test", post(post_discord_test))
}

fn lastfm_client_or_err(s: &AppState, need_session: bool) -> ApiResult<lastfm::LastfmClient> {
    let cfg = lastfm::lastfm_cfg(s);
    if cfg.api_key.trim().is_empty() || cfg.shared_secret.trim().is_empty() {
        return Err(AurisError::other(
            "Last.fm non configuré : api_key + shared_secret requis (Réglages → Last.fm)"
                .to_string(),
        )
        .into());
    }
    if need_session && cfg.session_key.trim().is_empty() {
        return Err(AurisError::other(
            "Last.fm : aucune session — faites « 1. Autoriser » puis « 2. Finaliser la session »"
                .to_string(),
        )
        .into());
    }
    Ok(lastfm::LastfmClient::new(cfg))
}

/// `POST /api/lastfm/test` — checks the config via `user.getInfo`.
async fn post_lastfm_test(State(s): State<AppState>) -> ApiResult<Json<serde_json::Value>> {
    let c = lastfm_client_or_err(&s, true)?;
    let v = c.user_info().await.map_err(AurisError::other)?;
    let user = v.get("user").cloned().unwrap_or(serde_json::Value::Null);
    Ok(Json(serde_json::json!({
        "ok": true,
        "name": user.get("name").cloned().unwrap_or(serde_json::Value::Null),
        "playcount": user.get("playcount").cloned().unwrap_or(serde_json::Value::Null),
        "url": user.get("url").cloned().unwrap_or(serde_json::Value::Null),
    })))
}

/// `POST /api/listenbrainz/test` — validates the configured ListenBrainz token (#108).
async fn post_listenbrainz_test(State(s): State<AppState>) -> ApiResult<Json<serde_json::Value>> {
    let cfg = listenbrainz::lb_cfg(&s);
    if cfg.user_token.trim().is_empty() {
        return Err(ApiError::from(AurisError::other(
            "ListenBrainz non configuré : user_token requis (Réglages → ListenBrainz)",
        )));
    }
    let c = listenbrainz::ListenBrainzClient::new(&cfg);
    let user = c.validate_token().await.map_err(AurisError::other)?;
    Ok(Json(serde_json::json!({ "ok": true, "user": user })))
}

/// POST /api/discord/test — Discord IPC handshake with the configured client_id (#115).
async fn post_discord_test(State(s): State<AppState>) -> ApiResult<Json<serde_json::Value>> {
    let cfg = discord::discord_cfg(&s);
    let r = discord::test(&cfg).await.map_err(AurisError::other)?;
    Ok(Json(r))
}

/// `POST /api/lastfm/token` — starts the authorization flow (auth.getToken).
/// Response: `{token, auth_url}` to open in a browser.
async fn post_lastfm_token(State(s): State<AppState>) -> ApiResult<Json<serde_json::Value>> {
    let c = lastfm_client_or_err(&s, false)?;
    let token = c.auth_get_token().await.map_err(AurisError::other)?;
    Ok(Json(serde_json::json!({
        "token": token,
        "auth_url": c.auth_url(&token),
    })))
}

#[derive(Deserialize)]
struct LastfmSessionBody {
    token: String,
}

/// `POST /api/lastfm/session` — exchanges an authorized token for a session
/// (`auth.getSession`). The UI then stores `session_key` in settings.
async fn post_lastfm_session(
    State(s): State<AppState>,
    Json(body): Json<LastfmSessionBody>,
) -> ApiResult<Json<serde_json::Value>> {
    let c = lastfm_client_or_err(&s, false)?;
    let (key, name) = c
        .auth_get_session(&body.token)
        .await
        .map_err(AurisError::other)?;
    Ok(Json(serde_json::json!({
        "session_key": key,
        "name": name,
    })))
}
