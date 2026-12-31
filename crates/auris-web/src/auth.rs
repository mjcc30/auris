//! Optional access token (#97) — Navidrome style: if `system.access_token`
//! is set in config.toml, the whole API (and websockets) require
//! authentication. Public pages (share links `/share/{token}`,
//! DLNA) stay accessible: their token is in the URL.
//!
//! A client authenticates either with a session cookie (web UI, set by
//! `POST /api/auth/login`), or with `Authorization: Bearer <token>`, or with
//! `?access_token=<token>` (browser websocket / socket.io clients).

use std::collections::HashMap;
use std::sync::RwLockWriteGuard;

use auris_core::RwLockExt;
use axum::{
    Json, Router,
    extract::{Request, State},
    http::{HeaderMap, HeaderName, StatusCode, header},
    middleware::Next,
    response::{IntoResponse, Response},
    routing::{get, post},
};
use serde::{Deserialize, Serialize};

use crate::AppState;

/// Value returned by GET/PUT /api/settings in place of real secrets (#97, #590).
pub(crate) const TOKEN_MASK: &str = "********";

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
        .read_or_recover()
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

/// The login sessions. After a panic with the lock held, a sign-out may be lost:
/// no session is trusted any more, and everyone signs in again (#614).
fn sessions(s: &AppState) -> RwLockWriteGuard<'_, HashMap<String, i64>> {
    s.sessions.write().unwrap_or_else(|poisoned| {
        s.sessions.clear_poison();
        let mut sessions = poisoned.into_inner();
        sessions.clear();
        tracing::warn!("sessions dropped after an earlier panic: sign in again");
        sessions
    })
}

fn session_valid(s: &AppState, sid: &str) -> bool {
    let mut w = sessions(s);
    let now = chrono::Utc::now().timestamp();
    // purge expired sessions along the way
    w.retain(|_, exp| *exp > now);
    matches!(w.get(sid), Some(exp) if *exp > now)
}

fn create_session(s: &AppState) -> String {
    let sid = uuid::Uuid::new_v4().to_string().replace('-', "");
    let exp = chrono::Utc::now().timestamp() + SESSION_TTL_SECS;
    sessions(s).insert(sid.clone(), exp);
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
pub(crate) fn same_origin(headers: &HeaderMap) -> bool {
    let Some(origin) = headers.get(header::ORIGIN) else {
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
        .filter_map(|h| headers.get(h)?.to_str().ok())
        .any(|host| host.eq_ignore_ascii_case(origin_host))
}

pub(crate) fn unauthorized() -> Response {
    (
        StatusCode::UNAUTHORIZED,
        Json(serde_json::json!({ "error": "auth required" })),
    )
        .into_response()
}

/// Middleware: 401 JSON if a token is configured and the request is not authenticated.
/// The calls Auris makes itself do not have the token: each has its own proof,
/// which opens its own route and nothing else (#991).
pub async fn require_auth(State(s): State<AppState>, req: Request, next: Next) -> Response {
    if !same_origin(req.headers()) {
        return (
            StatusCode::FORBIDDEN,
            Json(serde_json::json!({ "error": "origin not allowed" })),
        )
            .into_response();
    }
    if presented_token(&s, &req) {
        return next.run(req).await;
    }
    match (req.method().as_str(), req.uri().path()) {
        ("POST", "/api/spotify/event") if s.spotify.sent_event(req.headers()) => {
            next.run(req).await
        }
        ("GET", "/api/multiroom/clock") | ("POST", "/api/multiroom/receive") => {
            crate::multiroom::require_peer(&s, req, next).await
        }
        _ => unauthorized(),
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

/// #850: the session cookie is `Secure` when Auris sits behind a TLS proxy
/// (`system.behind_tls_proxy`) or the request says it came in over HTTPS
/// (`X-Forwarded-Proto: https`, set by `tailscale serve` and reverse proxies);
/// never over plain local HTTP, where a `Secure` cookie would be dropped.
fn cookie_secure(s: &AppState, headers: &HeaderMap) -> bool {
    s.settings.read_or_recover().system.behind_tls_proxy
        || headers
            .get("x-forwarded-proto")
            .and_then(|v| v.to_str().ok())
            .and_then(|v| v.split(',').next())
            .is_some_and(|v| v.trim().eq_ignore_ascii_case("https"))
}

fn session_cookie(sid: &str, max_age: i64, secure: bool) -> String {
    let secure = if secure { "; Secure" } else { "" };
    format!("auris_session={sid}; HttpOnly; SameSite=Lax; Path=/; Max-Age={max_age}{secure}")
}

async fn post_login(
    State(s): State<AppState>,
    headers: HeaderMap,
    Json(b): Json<LoginBody>,
) -> Response {
    match configured_token(&s) {
        None => Json(serde_json::json!({ "ok": true, "required": false })).into_response(),
        Some(want) => {
            if constant_time_eq(b.token.trim(), &want) {
                let sid = create_session(&s);
                (
                    StatusCode::OK,
                    [(
                        header::SET_COOKIE,
                        session_cookie(&sid, SESSION_TTL_SECS, cookie_secure(&s, &headers)),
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
                sessions(&s).remove(sid);
            }
        }
    }
    (
        StatusCode::OK,
        [(
            header::SET_COOKIE,
            session_cookie("", 0, cookie_secure(&s, req.headers())),
        )],
        Json(serde_json::json!({ "ok": true })),
    )
        .into_response()
}

pub(crate) fn normalize_opt_secret(v: &mut Option<String>, old: &Option<String>) {
    *v = match v.as_deref().map(str::trim) {
        Some(TOKEN_MASK) => old.clone(),
        Some("") | None => None,
        Some(t) => Some(t.to_string()),
    };
}

pub(crate) fn normalize_secret(v: &mut String, old: &str) {
    if v.trim() == TOKEN_MASK {
        *v = old.to_string();
    }
}

pub(crate) fn mask_opt_secret(v: &mut Option<String>) {
    if v.as_deref().is_some_and(|t| !t.trim().is_empty()) {
        *v = Some(TOKEN_MASK.to_string());
    }
}

pub(crate) fn mask_secret(v: &mut String) {
    if !v.trim().is_empty() {
        *v = TOKEN_MASK.to_string();
    }
}

/// Applies the mask/"unchanged" rule to all secret fields before validation
/// and persistence (#97, #590): `"********"` keeps the stored secret,
/// `""`/None removes it, otherwise the new value is kept.
pub(crate) fn normalize_secrets_in(
    mut new: auris_core::Settings,
    old: &auris_core::Settings,
) -> auris_core::Settings {
    normalize_opt_secret(&mut new.system.access_token, &old.system.access_token);
    normalize_secret(&mut new.lastfm.api_key, &old.lastfm.api_key);
    normalize_secret(&mut new.lastfm.shared_secret, &old.lastfm.shared_secret);
    normalize_secret(&mut new.lastfm.session_key, &old.lastfm.session_key);
    normalize_secret(
        &mut new.listenbrainz.user_token,
        &old.listenbrainz.user_token,
    );
    normalize_secret(&mut new.spotify.password, &old.spotify.password);
    new
}

/// Masks every secret field in the settings exposed over HTTP (#97, #590).
pub(crate) fn mask_secrets_out(mut s: auris_core::Settings) -> auris_core::Settings {
    mask_opt_secret(&mut s.system.access_token);
    mask_secret(&mut s.lastfm.api_key);
    mask_secret(&mut s.lastfm.shared_secret);
    mask_secret(&mut s.lastfm.session_key);
    mask_secret(&mut s.listenbrainz.user_token);
    mask_secret(&mut s.spotify.password);
    s
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn session_cookie_secure_only_when_asked_850() {
        let plain = session_cookie("abc", 60, false);
        assert_eq!(
            plain,
            "auris_session=abc; HttpOnly; SameSite=Lax; Path=/; Max-Age=60"
        );
        let tls = session_cookie("abc", 60, true);
        assert_eq!(tls, format!("{plain}; Secure"));
        // logout clears the cookie with the same attributes
        assert!(session_cookie("", 0, true).ends_with("Max-Age=0; Secure"));
    }

    #[test]
    fn constant_time_eq_basics() {
        assert!(constant_time_eq("abc123", "abc123"));
        assert!(!constant_time_eq("abc123", "abc124"));
        assert!(!constant_time_eq("abc123", "abc1234"));
    }

    #[test]
    fn mask_secrets_out_masks_non_empty_and_preserves_empty() {
        let mut s = auris_core::Settings::default();
        s.system.access_token = Some("   ".into());
        s.lastfm.api_key = "   ".into();
        let blank = mask_secrets_out(s);
        assert_eq!(blank.system.access_token.as_deref(), Some("   "));
        assert_eq!(blank.lastfm.api_key, "   ");
        assert_eq!(blank.lastfm.shared_secret, "");
        assert_eq!(blank.lastfm.session_key, "");
        assert_eq!(blank.listenbrainz.user_token, "");
        assert_eq!(blank.spotify.password, "");

        let mut filled = auris_core::Settings::default();
        let fixture = |tag: &str| format!("fixture-{tag}");
        filled.system.access_token = Some(fixture("acc"));
        filled.lastfm.api_key = fixture("key");
        filled.lastfm.shared_secret = fixture("sec");
        filled.lastfm.session_key = fixture("sk");
        filled.listenbrainz.user_token = fixture("lb");
        filled.spotify.password = fixture("sp");
        let masked = mask_secrets_out(filled);
        assert_eq!(masked.system.access_token.as_deref(), Some(TOKEN_MASK));
        assert_eq!(masked.lastfm.api_key, TOKEN_MASK);
        assert_eq!(masked.lastfm.shared_secret, TOKEN_MASK);
        assert_eq!(masked.lastfm.session_key, TOKEN_MASK);
        assert_eq!(masked.listenbrainz.user_token, TOKEN_MASK);
        assert_eq!(masked.spotify.password, TOKEN_MASK);
    }

    #[test]
    fn normalize_secrets_in_preserves_updates_and_clears_each_field() {
        let fixture = |tag: &str| format!("fixture-{tag}");
        let mut old = auris_core::Settings::default();
        old.system.access_token = Some(fixture("old-acc"));
        old.lastfm.api_key = fixture("old-api");
        old.lastfm.shared_secret = fixture("old-sec");
        old.lastfm.session_key = fixture("old-sk");
        old.listenbrainz.user_token = fixture("old-lb");
        old.spotify.password = fixture("old-sp");

        // Echoing mask (even with surrounding whitespace) keeps every old secret.
        let mut keep = auris_core::Settings::default();
        keep.system.access_token = Some(format!(" {TOKEN_MASK} "));
        keep.lastfm.api_key = format!(" {TOKEN_MASK} ");
        keep.lastfm.shared_secret = TOKEN_MASK.into();
        keep.lastfm.session_key = TOKEN_MASK.into();
        keep.listenbrainz.user_token = TOKEN_MASK.into();
        keep.spotify.password = TOKEN_MASK.into();
        let kept = normalize_secrets_in(keep, &old);
        assert_eq!(kept.system.access_token.as_deref(), Some("fixture-old-acc"));
        assert_eq!(kept.lastfm.api_key, "fixture-old-api");
        assert_eq!(kept.lastfm.shared_secret, "fixture-old-sec");
        assert_eq!(kept.lastfm.session_key, "fixture-old-sk");
        assert_eq!(kept.listenbrainz.user_token, "fixture-old-lb");
        assert_eq!(kept.spotify.password, fixture("old-sp"));

        // Explicit new values replace old secrets.
        let mut replace = auris_core::Settings::default();
        replace.system.access_token = Some(format!(" {} ", fixture("new-acc")));
        replace.lastfm.api_key = fixture("new-api");
        replace.lastfm.shared_secret = fixture("new-sec");
        replace.lastfm.session_key = fixture("new-sk");
        replace.listenbrainz.user_token = fixture("new-lb");
        replace.spotify.password = fixture("new-sp");
        let replaced = normalize_secrets_in(replace, &old);
        assert_eq!(
            replaced.system.access_token.as_deref(),
            Some("fixture-new-acc")
        );
        assert_eq!(replaced.lastfm.api_key, "fixture-new-api");
        assert_eq!(replaced.lastfm.shared_secret, "fixture-new-sec");
        assert_eq!(replaced.lastfm.session_key, "fixture-new-sk");
        assert_eq!(replaced.listenbrainz.user_token, "fixture-new-lb");
        assert_eq!(replaced.spotify.password, fixture("new-sp"));

        // Empty / None clears every secret.
        let mut clear = auris_core::Settings::default();
        clear.system.access_token = Some(String::new());
        let cleared = normalize_secrets_in(clear, &old);
        assert_eq!(cleared.system.access_token, None);
        assert_eq!(cleared.lastfm.api_key, "");
        assert_eq!(cleared.lastfm.shared_secret, "");
        assert_eq!(cleared.lastfm.session_key, "");
        assert_eq!(cleared.listenbrainz.user_token, "");
        assert_eq!(cleared.spotify.password, "");
    }
}
