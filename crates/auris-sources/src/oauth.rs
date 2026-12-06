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

/// Default Tidal web-player client_id (public, as embedded in the official
/// `login.tidal.com/authorize?...` URL) — #290.
pub const DEFAULT_TIDAL_CLIENT_ID: &str = "lXk5PGaISlQuYYxQ";
/// Default Tidal authorization server base.
pub const DEFAULT_TIDAL_AUTH_BASE: &str = "https://login.tidal.com";
/// Default Tidal token endpoint (overridable per source, e.g. test mirror).
pub const DEFAULT_TIDAL_TOKEN_URL: &str = "https://login.tidal.com/api/oauth2/token";
/// Default requested Tidal scopes (read user/library, write, subscription).
pub const DEFAULT_TIDAL_SCOPE: &str = "r_usr w_usr w_sub";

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
                )))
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

/// Loopback redirect listener (single use).
pub struct Loopback {
    pub port: u16,
    pub redirect_uri: String,
    listener: TcpListener,
}

impl Loopback {
    /// Binds an ephemeral port on 127.0.0.1.
    pub async fn bind() -> std::io::Result<Self> {
        let listener = TcpListener::bind("127.0.0.1:0").await?;
        let port = listener.local_addr()?.port();
        Ok(Loopback {
            port,
            redirect_uri: format!("http://127.0.0.1:{port}{CALLBACK_PATH}"),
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
    if !status.is_success() {
        return Err(AurisError::other(format!(
            "oauth: échange du code refusé (HTTP {status}): {}",
            body.chars().take(300).collect::<String>()
        )));
    }
    let mut tokens: OAuthTokens = serde_json::from_str(&body)
        .map_err(|e| AurisError::other(format!("oauth: réponse token illisible: {e}")))?;
    tokens.obtained_at = now_epoch();
    Ok(tokens)
}

#[cfg(test)]
mod tests {
    use super::*;
    use tokio::io::{AsyncReadExt, AsyncWriteExt};

    #[test]
    fn pkce_rfc7636_vector() {
        // RFC 7636 appendix B test vector.
        let verifier = "dBjftJeZ4CVP-mB92K27uhbUJU1p1r_wW1gFWFOEjXk";
        assert_eq!(
            pkce_challenge(verifier),
            "E9Melhoa2OwvFrEMTJguCHaoeK1t8URWbuGJSstw-cM"
        );
    }

    #[test]
    fn pkce_verifier_charset_and_length() {
        let v = pkce_verifier();
        assert!((43..=128).contains(&v.len()));
        assert!(v
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || "-_".contains(c)));
        assert_ne!(pkce_verifier(), pkce_verifier());
    }

    #[test]
    fn b64url_encoding() {
        assert_eq!(b64url_nopad(b"hello"), "aGVsbG8");
        assert_eq!(b64url_nopad(&[0xfb, 0xff, 0xfe]), "-__-");
        assert_eq!(b64url_nopad(b""), "");
    }

    #[test]
    fn authorize_url_params() {
        let url = build_authorize_url(
            "https://login.tidal.com/authorize",
            "CID",
            "http://127.0.0.1:4242/callback",
            "ST",
            "CH",
            Some("r_usr w_sub"),
            &[("client_unique_key", "KEY")],
        )
        .unwrap();
        assert!(url.starts_with("https://login.tidal.com/authorize?"));
        assert!(url.contains("response_type=code"));
        assert!(url.contains("client_id=CID"));
        assert!(url.contains("redirect_uri=http%3A%2F%2F127.0.0.1%3A4242%2Fcallback"));
        assert!(url.contains("state=ST"));
        assert!(url.contains("code_challenge=CH"));
        assert!(url.contains("code_challenge_method=S256"));
        assert!(url.contains("scope=r_usr+w_sub"));
        assert!(url.contains("client_unique_key=KEY"));
    }

    #[test]
    fn callback_parsing() {
        let p = parse_callback("/callback?code=ABC123&state=ST").unwrap();
        assert_eq!(
            p,
            CallbackParams {
                code: "ABC123".into(),
                state: "ST".into()
            }
        );
        assert!(parse_callback("/callback?state=ST").is_err()); // no code
        assert!(parse_callback("/callback?code=X").is_err()); // no state
        assert!(parse_callback("/elsewhere?code=X&state=Y").is_err()); // wrong path
        let e = parse_callback("/callback?error=access_denied&state=ST").unwrap_err();
        assert!(e.to_string().contains("access_denied"));
    }

    #[test]
    fn session_path_sanitized() {
        let dir = Path::new("/tmp/auris-data");
        assert_eq!(
            session_path(dir, "abc-123_X").unwrap(),
            PathBuf::from("/tmp/auris-data/oauth/abc-123_X.json")
        );
        assert!(session_path(dir, "../evil").is_err());
        assert!(session_path(dir, "").is_err());
        assert!(session_path(dir, "a/b").is_err());
    }

    #[test]
    fn session_save_load_roundtrip() {
        let dir = std::env::temp_dir().join(format!("auris-oauth-test-{}", std::process::id()));
        let path = session_path(&dir, "t1").unwrap();
        let tokens = OAuthTokens {
            access_token: "AT".into(),
            refresh_token: Some("RT".into()),
            token_type: "Bearer".into(),
            expires_in: Some(3600),
            scope: None,
            obtained_at: 1000,
        };
        save_session(&path, &tokens).unwrap();
        let loaded = load_session(&path).unwrap();
        assert_eq!(loaded.access_token, "AT");
        assert_eq!(loaded.refresh_token.as_deref(), Some("RT"));
        assert_eq!(loaded.expires_at(), Some(4600));
        assert!(loaded.is_expired(4600, 0));
        assert!(!loaded.is_expired(4599, 0));
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let mode = std::fs::metadata(&path).unwrap().permissions().mode() & 0o777;
            assert_eq!(mode, 0o600, "session file must be 0600");
        }
        remove_session(&path).unwrap();
        remove_session(&path).unwrap(); // idempotent
        assert!(load_session(&path).is_err());
        std::fs::remove_dir_all(&dir).ok();
    }

    #[test]
    fn token_form_fields() {
        let f = token_form("CID", "CODE", "http://127.0.0.1:1/callback", "VER");
        let m: std::collections::HashMap<_, _> = f.iter().cloned().collect();
        assert_eq!(m["grant_type"], "authorization_code");
        assert_eq!(m["client_id"], "CID");
        assert_eq!(m["code"], "CODE");
        assert_eq!(m["code_verifier"], "VER");
        assert_eq!(m["redirect_uri"], "http://127.0.0.1:1/callback");
    }

    /// Minimal one-shot HTTP server for the exchange test.
    async fn mock_token_server(
        expected_substr: &'static str,
    ) -> (u16, tokio::task::JoinHandle<String>) {
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let port = listener.local_addr().unwrap().port();
        let h = tokio::spawn(async move {
            let (mut sock, _) = listener.accept().await.unwrap();
            let mut buf = vec![0u8; 16384];
            let n = sock.read(&mut buf).await.unwrap();
            let req = String::from_utf8_lossy(&buf[..n]).to_string();
            assert!(req.starts_with("POST / HTTP/1.1"), "{req}");
            assert!(req.contains(expected_substr), "{req}");
            let body = r#"{"access_token":"AT","refresh_token":"RT","token_type":"Bearer","expires_in":3600}"#;
            let resp = format!(
                "HTTP/1.1 200 OK\r\ncontent-type: application/json\r\ncontent-length: {}\r\nconnection: close\r\n\r\n{}",
                body.len(),
                body
            );
            sock.write_all(resp.as_bytes()).await.unwrap();
            req
        });
        (port, h)
    }

    #[tokio::test]
    async fn exchange_code_against_mock() {
        let (port, h) = mock_token_server("code_verifier=VER").await;
        let client = reqwest::Client::new();
        let form = token_form("CID", "CODE", "http://127.0.0.1:9/callback", "VER");
        let tokens = exchange_code(&client, &format!("http://127.0.0.1:{port}/"), &form)
            .await
            .unwrap();
        assert_eq!(tokens.access_token, "AT");
        assert_eq!(tokens.expires_in, Some(3600));
        assert!(tokens.obtained_at > 0);
        h.await.unwrap();
    }

    #[tokio::test]
    async fn loopback_waits_and_verifies_state() {
        let lb = Loopback::bind().await.unwrap();
        let port = lb.port;
        let state = new_state();
        let state2 = state.clone();
        let wait =
            tokio::spawn(
                async move { lb.wait_for_callback(&state2, Duration::from_secs(5)).await },
            );
        // simulate the provider redirect
        let mut sock = tokio::net::TcpStream::connect(("127.0.0.1", port))
            .await
            .unwrap();
        sock.write_all(
            format!("GET /callback?code=XYZ&state={state} HTTP/1.1\r\nHost: 127.0.0.1\r\n\r\n")
                .as_bytes(),
        )
        .await
        .unwrap();
        let mut resp = String::new();
        sock.read_to_string(&mut resp).await.unwrap();
        assert!(resp.starts_with("HTTP/1.1 200 OK"), "{resp}");
        let params = wait.await.unwrap().unwrap();
        assert_eq!(params.code, "XYZ");
        assert_eq!(params.state, state);
    }

    #[tokio::test]
    async fn loopback_rejects_state_mismatch() {
        let lb = Loopback::bind().await.unwrap();
        let port = lb.port;
        let wait = tokio::spawn(async move {
            lb.wait_for_callback("expected", Duration::from_secs(5))
                .await
        });
        let mut sock = tokio::net::TcpStream::connect(("127.0.0.1", port))
            .await
            .unwrap();
        sock.write_all(b"GET /callback?code=XYZ&state=wrong HTTP/1.1\r\nHost: x\r\n\r\n")
            .await
            .unwrap();
        let mut resp = String::new();
        sock.read_to_string(&mut resp).await.unwrap();
        let err = wait.await.unwrap().unwrap_err();
        assert!(err.to_string().contains("state mismatch"), "{err}");
    }
}
