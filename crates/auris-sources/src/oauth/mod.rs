//! OAuth 2.0 redirect flow with PKCE, shared by account-based sources
//! (#290 Tidal, #289 Qobuz).
//!
//! Flow: the UI calls `POST /api/sources/{id}/oauth/start`, which builds an
//! authorize URL; the user opens it in a browser and signs in with their
//! provider account (e.g. Google sign-in, like Volumio) — no email,
//! password or token is ever typed into Auris. The provider redirects to a
//! loopback listener (`http://127.0.0.1:<port>/callback?code=...&state=...`),
//! the code is exchanged against the token endpoint using the PKCE
//! verifier, and the tokens are stored **locally only** (0600 file under
//! `<data-dir>/oauth/`), never in git nor in config.toml.

use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use auris_core::{AurisError, Result};
use sha2::{Digest, Sha256};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::TcpListener;

/// Error for a Tidal source without `client_id` (#516): the OAuth flow needs
/// the developer-portal app id, entered per source like Jamendo's — no
/// hardcoded default anymore. The app must register the loopback redirect
/// (`http://127.0.0.1:<port>/callback`), otherwise Tidal answers error 1005 (#512).
pub fn missing_client_id() -> AurisError {
    AurisError::other(
        "Tidal: client_id manquant — créez une app sur developer.tidal.com, enregistrez-y          la redirect_uri loopback (http://127.0.0.1:<port>/callback), puis renseignez son          client_id dans le formulaire d'ajout de source ou `client_id = \"…\"`          (kind = \"tidal\") dans config.toml",
    )
}
/// Default Tidal authorization server base.
pub const DEFAULT_TIDAL_AUTH_BASE: &str = "https://login.tidal.com";
/// Default Tidal token endpoint (overridable per source, e.g. test mirror).
/// auth.tidal.com answers plain JSON; login.tidal.com/api/... is behind the
/// DataDome captcha wall for server-side POSTs — #512.
pub const DEFAULT_TIDAL_TOKEN_URL: &str = "https://auth.tidal.com/v1/oauth2/token";
/// Default requested Tidal scopes (read user/library, write, subscription).
pub const DEFAULT_TIDAL_SCOPE: &str = "r_usr w_usr w_sub";
/// Default host advertised in the OAuth redirect_uri. Loopback, not the LAN
/// IP: Tidal only honors redirect URIs registered on the developer-portal app
/// (127.0.0.1 / localhost), anything else fails with error 1005 — #512.
pub const DEFAULT_TIDAL_REDIRECT_HOST: &str = "127.0.0.1";

/// Path served by the loopback listener.
pub const CALLBACK_PATH: &str = "/callback";

/// base64url without padding (RFC 7636).
pub fn b64url_nopad(data: &[u8]) -> String {
    const A: &[u8] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789-_";
    let mut out = String::with_capacity(data.len().div_ceil(3) * 4);
    for chunk in data.chunks(3) {
        let b = [
            chunk[0],
            *chunk.get(1).unwrap_or(&0),
            *chunk.get(2).unwrap_or(&0),
        ];
        let n = ((b[0] as u32) << 16) | ((b[1] as u32) << 8) | b[2] as u32;
        out.push(A[(n >> 18) as usize & 63] as char);
        out.push(A[(n >> 12) as usize & 63] as char);
        if chunk.len() > 1 {
            out.push(A[(n >> 6) as usize & 63] as char);
        }
        if chunk.len() > 2 {
            out.push(A[n as usize & 63] as char);
        }
    }
    out
}

/// Random PKCE code verifier (64 hex chars, within the allowed 43-128 range).
pub fn pkce_verifier() -> String {
    format!(
        "{}{}",
        uuid::Uuid::new_v4().simple(),
        uuid::Uuid::new_v4().simple()
    )
}

/// S256 PKCE challenge for a verifier.
pub fn pkce_challenge(verifier: &str) -> String {
    b64url_nopad(&Sha256::digest(verifier.as_bytes()))
}

/// Random anti-CSRF state.
pub fn new_state() -> String {
    uuid::Uuid::new_v4().simple().to_string()
}

/// Current time as epoch seconds.
pub fn now_epoch() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0)
}

/// Builds the authorize URL (response_type=code, PKCE S256, state).
pub fn build_authorize_url(
    auth_endpoint: &str,
    client_id: &str,
    redirect_uri: &str,
    state: &str,
    challenge: &str,
    scope: Option<&str>,
    extra: &[(&str, &str)],
) -> Result<String> {
    let mut url = url::Url::parse(auth_endpoint)
        .map_err(|e| AurisError::other(format!("oauth: authorize endpoint invalide: {e}")))?;
    {
        let mut q = url.query_pairs_mut();
        q.append_pair("response_type", "code");
        q.append_pair("client_id", client_id);
        q.append_pair("redirect_uri", redirect_uri);
        q.append_pair("state", state);
        q.append_pair("code_challenge", challenge);
        q.append_pair("code_challenge_method", "S256");
        if let Some(s) = scope {
            q.append_pair("scope", s);
        }
        for (k, v) in extra {
            q.append_pair(k, v);
        }
    }
    Ok(url.to_string())
}

/// Parsed OAuth redirect callback parameters.
#[derive(Debug, Clone, PartialEq)]
pub struct CallbackParams {
    pub code: String,
    pub state: String,
}

/// Parses the request target of the loopback callback
/// (`/callback?code=...&state=...`, or `?error=...` on provider refusal).
pub fn parse_callback(target: &str) -> Result<CallbackParams> {
    let url = url::Url::parse(&format!("http://127.0.0.1{target}"))
        .map_err(|e| AurisError::other(format!("oauth: callback invalide: {e}")))?;
    if url.path() != CALLBACK_PATH {
        return Err(AurisError::other(format!(
            "oauth: chemin inattendu {}",
            url.path()
        )));
    }
    let mut code = None;
    let mut state = None;
    for (k, v) in url.query_pairs() {
        match k.as_ref() {
            "code" => code = Some(v.into_owned()),
            "state" => state = Some(v.into_owned()),
            "error" => {
                return Err(AurisError::other(format!(
                    "oauth: le fournisseur a refusé l'autorisation ({v})"
                )));
            }
            _ => {}
        }
    }
    Ok(CallbackParams {
        code: code.ok_or_else(|| AurisError::other("oauth: paramètre code manquant"))?,
        state: state.ok_or_else(|| AurisError::other("oauth: paramètre state manquant"))?,
    })
}

/// Tokens returned by the token endpoint, persisted as the local session.
#[derive(Debug, Clone, serde::Serialize, serde::Deserialize)]
pub struct OAuthTokens {
    pub access_token: String,
    #[serde(default)]
    pub refresh_token: Option<String>,
    #[serde(default)]
    pub token_type: String,
    /// Lifetime in seconds, if the provider sent it.
    #[serde(default)]
    pub expires_in: Option<u64>,
    #[serde(default)]
    pub scope: Option<String>,
    /// Epoch seconds at which the tokens were obtained.
    #[serde(default)]
    pub obtained_at: u64,
    /// Qobuz has no public OAuth redirect (partner-only API, #289): the user
    /// pastes the `user_auth_token` of their play.qobuz.com session instead.
    /// Stored only in the local 0600 session file, like the OAuth tokens.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub qobuz_user_auth_token: Option<String>,
    /// Optional Qobuz app_id override carried with a pasted token (#289).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub qobuz_app_id: Option<String>,
    /// Optional Qobuz app_secret override carried with a pasted token (#289).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub qobuz_app_secret: Option<String>,
}

impl OAuthTokens {
    /// Absolute expiry time (epoch seconds), if known.
    pub fn expires_at(&self) -> Option<u64> {
        self.expires_in.map(|d| self.obtained_at + d)
    }

    /// True if the access token is expired (or within `leeway` of expiring).
    pub fn is_expired(&self, now: u64, leeway: u64) -> bool {
        self.expires_at()
            .map(|e| now + leeway >= e)
            .unwrap_or(false)
    }

    /// True when a refresh_token is available (auto-renewal possible, #290).
    pub fn can_refresh(&self) -> bool {
        self.refresh_token
            .as_ref()
            .is_some_and(|t| !t.trim().is_empty())
    }

    /// Merges a refreshed token set with the previous session: when the
    /// provider omits `refresh_token` in the answer, the previous one stays
    /// valid (RFC 6749 §6) and is carried over.
    pub fn merged_with_refresh(&self, old: &OAuthTokens) -> OAuthTokens {
        let mut t = self.clone();
        if t.refresh_token.is_none() {
            t.refresh_token = old.refresh_token.clone();
        }
        t
    }
}

/// Session file path for a source: `<data_dir>/oauth/<id>.json`.
/// The id is sanitized to stay inside the `oauth/` directory.
pub fn session_path(data_dir: &Path, source_id: &str) -> Result<PathBuf> {
    if source_id.is_empty()
        || source_id.len() > 64
        || !source_id
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_')
    {
        return Err(AurisError::other("oauth: id de source invalide"));
    }
    Ok(data_dir.join("oauth").join(format!("{source_id}.json")))
}

/// Persists the session atomically (tmp + rename) with mode 0600 on Unix.
pub fn save_session(path: &Path, tokens: &OAuthTokens) -> Result<()> {
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent)
            .map_err(|e| AurisError::other(format!("oauth: création du dossier session: {e}")))?;
    }
    let tmp = path.with_extension("json.tmp");
    std::fs::write(&tmp, serde_json::to_vec_pretty(tokens).unwrap_or_default())
        .map_err(|e| AurisError::other(format!("oauth: écriture session: {e}")))?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(&tmp, std::fs::Permissions::from_mode(0o600))
            .map_err(|e| AurisError::other(format!("oauth: permissions session: {e}")))?;
    }
    std::fs::rename(&tmp, path)
        .map_err(|e| AurisError::other(format!("oauth: renommage session: {e}")))?;
    Ok(())
}

/// Loads a persisted session.
pub fn load_session(path: &Path) -> Result<OAuthTokens> {
    let data = std::fs::read(path).map_err(|e| {
        AurisError::other(format!("oauth: lecture session {}: {e}", path.display()))
    })?;
    serde_json::from_slice(&data)
        .map_err(|e| AurisError::other(format!("oauth: session illisible: {e}")))
}

/// Deletes a persisted session (logout). Missing file is not an error.
pub fn remove_session(path: &Path) -> Result<()> {
    match std::fs::remove_file(path) {
        Ok(()) => Ok(()),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(()),
        Err(e) => Err(AurisError::other(format!(
            "oauth: suppression session: {e}"
        ))),
    }
}

/// Primary LAN IPv4 of this machine (UDP connect trick: no packet is sent).
/// Used so the OAuth redirect lands back on Auris even when the browser
/// runs on another device of the network (#290). None when unknown.
pub fn lan_ipv4() -> Option<String> {
    let sock = std::net::UdpSocket::bind("0.0.0.0:0").ok()?;
    sock.connect("8.8.8.8:80").ok()?;
    match sock.local_addr().ok()?.ip() {
        std::net::IpAddr::V4(v4) if !v4.is_loopback() && !v4.is_unspecified() => {
            Some(v4.to_string())
        }
        _ => None,
    }
}

/// Loopback redirect listener (single use). Binds all interfaces so the
/// callback also arrives when the browser runs on another LAN device (#290).
pub struct Loopback {
    pub port: u16,
    pub redirect_uri: String,
    listener: TcpListener,
}

impl Loopback {
    /// Binds an ephemeral port and advertises the machine LAN IP in the
    /// redirect URI (fallback: 127.0.0.1). Previously the URI was always
    /// 127.0.0.1, so authorizing from another device ended on about:blank.
    pub async fn bind() -> std::io::Result<Self> {
        let host = lan_ipv4().unwrap_or_else(|| "127.0.0.1".to_string());
        Self::bind_on(&host).await
    }

    /// Binds an ephemeral port on all interfaces and advertises `host` in
    /// the redirect URI.
    pub async fn bind_on(host: &str) -> std::io::Result<Self> {
        Self::bind_on_port(host, None).await
    }

    /// Binds `preferred_port` on all interfaces when free (so the redirect URI
    /// can match a fixed redirect URI registered on the provider app, #512),
    /// otherwise falls back to an ephemeral port.
    pub async fn bind_on_port(host: &str, preferred_port: Option<u16>) -> std::io::Result<Self> {
        let listener = match preferred_port {
            Some(port) => match TcpListener::bind(("0.0.0.0", port)).await {
                Ok(l) => l,
                Err(_) => TcpListener::bind("0.0.0.0:0").await?,
            },
            None => TcpListener::bind("0.0.0.0:0").await?,
        };
        let port = listener.local_addr()?.port();
        Ok(Loopback {
            port,
            redirect_uri: format!("http://{host}:{port}{CALLBACK_PATH}"),
            listener,
        })
    }

    /// Waits for exactly one callback request, verifies the state, and
    /// answers 200 with a small confirmation page.
    pub async fn wait_for_callback(
        self,
        expect_state: &str,
        timeout: Duration,
    ) -> Result<CallbackParams> {
        let accept = async {
            let (mut sock, _) = self
                .listener
                .accept()
                .await
                .map_err(|e| AurisError::other(format!("oauth: accept loopback: {e}")))?;
            let mut buf = vec![0u8; 8192];
            let n = sock
                .read(&mut buf)
                .await
                .map_err(|e| AurisError::other(format!("oauth: lecture callback: {e}")))?;
            let req = String::from_utf8_lossy(&buf[..n]);
            let target = req
                .lines()
                .next()
                .and_then(|l| l.split_whitespace().nth(1))
                .unwrap_or("");
            let params = parse_callback(target)?;
            if params.state != expect_state {
                return Err(AurisError::other("oauth: state mismatch (CSRF)"));
            }
            let body = "<html><body><h3>Auris</h3><p>Connexion r&eacute;ussie &mdash; retournez &agrave; l'application.</p></body></html>";
            let resp = format!(
                "HTTP/1.1 200 OK\r\ncontent-type: text/html; charset=utf-8\r\ncontent-length: {}\r\nconnection: close\r\n\r\n{}",
                body.len(),
                body
            );
            sock.write_all(resp.as_bytes())
                .await
                .map_err(|e| AurisError::other(format!("oauth: réponse loopback: {e}")))?;
            Ok(params)
        };
        tokio::time::timeout(timeout, accept)
            .await
            .map_err(|_| AurisError::other("oauth: délai d'attente du navigateur dépassé"))?
    }
}

/// Form fields for the authorization-code exchange (PKCE).
pub fn token_form(
    client_id: &str,
    code: &str,
    redirect_uri: &str,
    verifier: &str,
) -> Vec<(String, String)> {
    vec![
        ("grant_type".into(), "authorization_code".into()),
        ("client_id".into(), client_id.into()),
        ("code".into(), code.into()),
        ("redirect_uri".into(), redirect_uri.into()),
        ("code_verifier".into(), verifier.into()),
    ]
}

/// Parses a token-endpoint answer (shared by the async and blocking variants).
fn parse_token_response(status: reqwest::StatusCode, body: &str) -> Result<OAuthTokens> {
    if !status.is_success() {
        return Err(AurisError::other(format!(
            "oauth: échange refusé (HTTP {status}): {}",
            body.chars().take(300).collect::<String>()
        )));
    }
    let mut tokens: OAuthTokens = serde_json::from_str(body)
        .map_err(|e| AurisError::other(format!("oauth: réponse token illisible: {e}")))?;
    tokens.obtained_at = now_epoch();
    Ok(tokens)
}

/// Exchanges an authorization code against the token endpoint.
pub async fn exchange_code(
    client: &reqwest::Client,
    token_url: &str,
    form: &[(String, String)],
) -> Result<OAuthTokens> {
    let form: Vec<(&str, &str)> = form.iter().map(|(k, v)| (k.as_str(), v.as_str())).collect();
    let resp = client
        .post(token_url)
        .form(&form)
        .send()
        .await
        .map_err(|e| AurisError::other(format!("oauth: token endpoint: {e}")))?;
    let status = resp.status();
    let body = resp
        .text()
        .await
        .map_err(|e| AurisError::other(format!("oauth: lecture réponse token: {e}")))?;
    parse_token_response(status, &body)
}

/// Blocking variant of `exchange_code` for the source backends, which run in
/// `tokio::task::spawn_blocking` (#290 refresh flow).
pub fn exchange_code_blocking(
    client: &reqwest::blocking::Client,
    token_url: &str,
    form: &[(String, String)],
) -> Result<OAuthTokens> {
    let form: Vec<(&str, &str)> = form.iter().map(|(k, v)| (k.as_str(), v.as_str())).collect();
    let resp = client
        .post(token_url)
        .form(&form)
        .send()
        .map_err(|e| AurisError::other(format!("oauth: token endpoint: {e}")))?;
    let status = resp.status();
    let body = resp
        .text()
        .map_err(|e| AurisError::other(format!("oauth: lecture réponse token: {e}")))?;
    parse_token_response(status, &body)
}

/// Form fields for the refresh_token grant (auto-renewal, #290).
pub fn refresh_form(client_id: &str, refresh_token: &str) -> Vec<(String, String)> {
    vec![
        ("grant_type".into(), "refresh_token".into()),
        ("client_id".into(), client_id.into()),
        ("refresh_token".into(), refresh_token.into()),
    ]
}

/// Blocking refresh_token exchange (#290): renews an expired access token
/// without user interaction. The caller persists the result with
/// `merged_with_refresh` so an omitted refresh_token keeps the old one.
pub fn exchange_refresh_blocking(
    client: &reqwest::blocking::Client,
    token_url: &str,
    client_id: &str,
    refresh_token: &str,
) -> Result<OAuthTokens> {
    let form = refresh_form(client_id, refresh_token);
    exchange_code_blocking(client, token_url, &form)
}

#[cfg(test)]
mod tests;
