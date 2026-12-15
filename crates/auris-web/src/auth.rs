//! Optional access token (#97) — Navidrome style: if `system.access_token`
//! is set in config.toml, the whole API (and websockets) require
//! authentication. Public pages (share links `/share/{token}`,
//! DLNA) stay accessible: their token is in the URL.
//!
//! A client authenticates either with a session cookie (web UI, set by
//! `POST /api/auth/login`), or with `Authorization: Bearer <token>`, or with
//! `?access_token=<token>` (browser websocket / socket.io clients).

use axum::{
    Json, Router,
    extract::{Request, State},
    http::{HeaderName, StatusCode, header},
    middleware::Next,
    response::{IntoResponse, Response},
    routing::{get, post},
};
use serde::{Deserialize, Serialize};

use crate::AppState;

/// Value returned by GET /api/settings in place of the real token (#97).
pub const TOKEN_MASK: &str = "********";

/// Lifetime of a login session (30 days).
const SESSION_TTL_SECS: i64 = 30 * 24 * 3600;

#[derive(Serialize)]
pub struct AuthStatus {
    /// An access token is configured: the API is protected.
    pub required: bool,
    /// The current request is authenticated.
    pub authenticated: bool,
}

#[derive(Deserialize)]
struct LoginBody {
    token: String,
}

/// Public authentication routes.
pub fn router() -> Router<AppState> {
    Router::new()
        .route("/api/auth/status", get(get_status))
        .route("/api/auth/login", post(post_login))
        .route("/api/auth/logout", post(post_logout))
}

/// Configured token (None = open access, default behavior).
pub(crate) fn configured_token(s: &AppState) -> Option<String> {
    s.settings
        .read()
        .unwrap()
        .system
        .access_token
        .clone()
        .filter(|t| !t.trim().is_empty())
}

/// Constant-time comparison.
pub(crate) fn constant_time_eq(a: &str, b: &str) -> bool {
    let (a, b) = (a.as_bytes(), b.as_bytes());
    if a.len() != b.len() {
        return false;
    }
    let mut diff = 0u8;
    for i in 0..a.len() {
        diff |= a[i] ^ b[i];
    }
    diff == 0
}

fn session_valid(s: &AppState, sid: &str) -> bool {
    let mut w = s.sessions.write().unwrap();
    let now = chrono::Utc::now().timestamp();
    // purge expired sessions along the way
    w.retain(|_, exp| *exp > now);
    matches!(w.get(sid), Some(exp) if *exp > now)
}

fn create_session(s: &AppState) -> String {
    let sid = uuid::Uuid::new_v4().to_string().replace('-', "");
    let exp = chrono::Utc::now().timestamp() + SESSION_TTL_SECS;
    s.sessions.write().unwrap().insert(sid.clone(), exp);
    sid
}

/// Extracts the token presented by the request: Bearer header, session cookie,
/// or `access_token` query (browser websocket).
fn presented_token(s: &AppState, req: &Request) -> bool {
    let Some(want) = configured_token(s) else {
        return true; // no token configured: everything is open
    };
    // 1. Authorization: Bearer <token>
    if let Some(v) = req
        .headers()
        .get(header::AUTHORIZATION)
        .and_then(|h| h.to_str().ok())
        && let Some(t) = v.strip_prefix("Bearer ")
    {
        return constant_time_eq(t.trim(), &want);
    }
    // 2. cookie auris_session=<sid>
    if let Some(c) = req
        .headers()
        .get(header::COOKIE)
        .and_then(|h| h.to_str().ok())
    {
        for part in c.split(';') {
            let part = part.trim();
            if let Some(sid) = part.strip_prefix("auris_session=")
                && session_valid(s, sid)
            {
                return true;
            }
        }
    }
    // 3. query ?access_token=<token> (browser WebSocket, socket.io clients)
    if let Some(q) = req.uri().query() {
        for kv in q.split('&') {
            if let Some(v) = kv.strip_prefix("access_token=") {
                let v = v.trim();
                if !v.is_empty() && constant_time_eq(v, &want) {
                    return true;
                }
            }
        }
    }
    false
}

/// #589: a browser sends `Origin` on cross-site requests (fetch, form POST,
/// WebSocket). Without it (curl, native apps, navigations) the request passes;
/// with it, its host must be ours: `Host`, or `X-Forwarded-Host` behind a
/// reverse proxy (a cross-site page cannot set that header without a preflight).
fn same_origin(req: &Request) -> bool {
    let Some(origin) = req.headers().get(header::ORIGIN) else {
        return true;
    };
    let Some(origin_host) = origin
        .to_str()
        .ok()
        .and_then(|o| o.split_once("://"))
        .map(|(_, host)| host)
    else {
        return false; // "null" (sandboxed iframe, file://) or garbage
    };
    [header::HOST, HeaderName::from_static("x-forwarded-host")]
        .iter()
        .filter_map(|h| req.headers().get(h)?.to_str().ok())
        .any(|host| host.eq_ignore_ascii_case(origin_host))
}

/// Middleware: 401 JSON if a token is configured and the request is not authenticated.
pub async fn require_auth(State(s): State<AppState>, req: Request, next: Next) -> Response {
    if !same_origin(&req) {
        return (
            StatusCode::FORBIDDEN,
            Json(serde_json::json!({ "error": "origin not allowed" })),
        )
            .into_response();
    }
    if presented_token(&s, &req) {
        next.run(req).await
    } else {
        (
            StatusCode::UNAUTHORIZED,
            Json(serde_json::json!({ "error": "auth required" })),
        )
            .into_response()
    }
}

async fn get_status(State(s): State<AppState>, req: Request) -> Json<AuthStatus> {
    let required = configured_token(&s).is_some();
    let authenticated = !required || presented_token(&s, &req);
    Json(AuthStatus {
        required,
        authenticated,
    })
}

async fn post_login(State(s): State<AppState>, Json(b): Json<LoginBody>) -> Response {
    match configured_token(&s) {
        None => Json(serde_json::json!({ "ok": true, "required": false })).into_response(),
        Some(want) => {
            if constant_time_eq(b.token.trim(), &want) {
                let sid = create_session(&s);
                (
                    StatusCode::OK,
                    [(
                        header::SET_COOKIE,
                        format!(
                            "auris_session={sid}; HttpOnly; SameSite=Lax; Path=/; Max-Age={SESSION_TTL_SECS}"
                        ),
                    )],
                    Json(serde_json::json!({ "ok": true, "required": true })),
                )
                    .into_response()
            } else {
                // slows down brute-force attempts
                tokio::time::sleep(std::time::Duration::from_millis(500)).await;
                (
                    StatusCode::UNAUTHORIZED,
                    Json(serde_json::json!({ "error": "token invalide" })),
                )
                    .into_response()
            }
        }
    }
}

async fn post_logout(State(s): State<AppState>, req: Request) -> Response {
    if let Some(c) = req
        .headers()
        .get(header::COOKIE)
        .and_then(|h| h.to_str().ok())
    {
        for part in c.split(';') {
            if let Some(sid) = part.trim().strip_prefix("auris_session=") {
                s.sessions.write().unwrap().remove(sid);
            }
        }
    }
    (
        StatusCode::OK,
        [(
            header::SET_COOKIE,
            "auris_session=; HttpOnly; SameSite=Lax; Path=/; Max-Age=0".to_string(),
        )],
        Json(serde_json::json!({ "ok": true })),
    )
        .into_response()
}

/// Applies the mask/"unchanged" on `access_token` before persisting (#97):
/// `"********"` = keep the old one, `""`/None = remove, otherwise new value.
pub fn normalize_token_in(
    mut new: auris_core::Settings,
    old: Option<String>,
) -> auris_core::Settings {
    match new.system.access_token.as_deref().map(str::trim) {
        Some(TOKEN_MASK) => new.system.access_token = old,
        Some("") => new.system.access_token = None,
        Some(t) => new.system.access_token = Some(t.to_string()),
        None => new.system.access_token = None,
    }
    new
}

/// Masks the token in the settings exposed to the UI.
pub fn mask_token_out(mut s: auris_core::Settings) -> auris_core::Settings {
    if s.system
        .access_token
        .as_deref()
        .map(|t| !t.trim().is_empty())
        .unwrap_or(false)
    {
        s.system.access_token = Some(TOKEN_MASK.to_string());
    }
    s
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn constant_time_eq_basics() {
        assert!(constant_time_eq("abc123", "abc123"));
        assert!(!constant_time_eq("abc123", "abc124"));
        assert!(!constant_time_eq("abc123", "abc1234"));
    }
}
