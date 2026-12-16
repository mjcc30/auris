use super::*;
use std::net::Ipv4Addr;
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
    assert!(
        v.chars()
            .all(|c| c.is_ascii_alphanumeric() || "-_".contains(c))
    );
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
        qobuz_user_auth_token: None,
        qobuz_app_id: None,
        qobuz_app_secret: None,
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
        let body =
            r#"{"access_token":"AT","refresh_token":"RT","token_type":"Bearer","expires_in":3600}"#;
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

#[test]
fn refresh_form_fields() {
    let f = refresh_form("CID", "RT");
    let m: std::collections::HashMap<_, _> = f.iter().cloned().collect();
    assert_eq!(m["grant_type"], "refresh_token");
    assert_eq!(m["client_id"], "CID");
    assert_eq!(m["refresh_token"], "RT");
    assert!(!m.contains_key("code"));
    assert!(!m.contains_key("code_verifier"));
}

#[test]
fn merged_refresh_keeps_old_token_when_provider_omits_it() {
    // RFC 6749 §6: if the refresh response has no refresh_token, the old one stays valid.
    let old = OAuthTokens {
        access_token: "AT1".into(),
        refresh_token: Some("RT1".into()),
        token_type: "Bearer".into(),
        expires_in: Some(3600),
        scope: None,
        obtained_at: 1000,
        qobuz_user_auth_token: None,
        qobuz_app_id: None,
        qobuz_app_secret: None,
    };
    let fresh = OAuthTokens {
        access_token: "AT2".into(),
        refresh_token: None,
        token_type: "Bearer".into(),
        expires_in: Some(3600),
        scope: None,
        obtained_at: 2000,
        qobuz_user_auth_token: None,
        qobuz_app_id: None,
        qobuz_app_secret: None,
    };
    let merged = fresh.merged_with_refresh(&old);
    assert_eq!(merged.access_token, "AT2");
    assert_eq!(merged.refresh_token.as_deref(), Some("RT1"));
    // a new refresh_token, when sent, replaces the old one
    let fresh2 = OAuthTokens {
        refresh_token: Some("RT2".into()),
        ..fresh.clone()
    };
    assert_eq!(
        fresh2.merged_with_refresh(&old).refresh_token.as_deref(),
        Some("RT2")
    );
}

/// Minimal blocking HTTP server on a std thread: answers `POST /token` with a
/// refresh response (no refresh_token inside) and counts calls.
fn mock_refresh_server(
    expected_substr: &'static str,
) -> (u16, std::sync::Arc<std::sync::atomic::AtomicUsize>) {
    use std::io::{Read, Write};
    let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let port = listener.local_addr().unwrap().port();
    let calls = std::sync::Arc::new(std::sync::atomic::AtomicUsize::new(0));
    let calls2 = calls.clone();
    std::thread::spawn(move || {
        for stream in listener.incoming() {
            let mut stream = stream.unwrap();
            let mut buf = vec![0u8; 16384];
            let n = stream.read(&mut buf).unwrap();
            let req = String::from_utf8_lossy(&buf[..n]).to_string();
            calls2.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
            assert!(req.contains(expected_substr), "{req}");
            let body = r#"{"access_token":"AT-NEW","token_type":"Bearer","expires_in":3600}"#;
            let resp = format!(
                "HTTP/1.1 200 OK\r\ncontent-type: application/json\r\ncontent-length: {}\r\nconnection: close\r\n\r\n{}",
                body.len(),
                body
            );
            stream.write_all(resp.as_bytes()).unwrap();
        }
    });
    (port, calls)
}

#[test]
fn exchange_refresh_blocking_against_mock() {
    let (port, calls) = mock_refresh_server("grant_type=refresh_token");
    let client = reqwest::blocking::Client::new();
    let tokens = exchange_refresh_blocking(
        &client,
        &format!("http://127.0.0.1:{port}/token"),
        "CID",
        "RT-OLD",
    )
    .unwrap();
    assert_eq!(tokens.access_token, "AT-NEW");
    assert_eq!(tokens.refresh_token, None); // provider omitted it: caller merges
    assert!(tokens.obtained_at > 0);
    assert_eq!(calls.load(std::sync::atomic::Ordering::SeqCst), 1);
}

#[test]
fn exchange_code_blocking_rejects_http_error() {
    use std::io::{Read, Write};
    let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let port = listener.local_addr().unwrap().port();
    std::thread::spawn(move || {
        let (mut stream, _) = listener.accept().unwrap();
        let mut buf = vec![0u8; 16384];
        let _ = stream.read(&mut buf).unwrap();
        let body = r#"{"error":"invalid_grant"}"#;
        let resp = format!(
            "HTTP/1.1 400 Bad Request\r\ncontent-type: application/json\r\ncontent-length: {}\r\nconnection: close\r\n\r\n{}",
            body.len(),
            body
        );
        stream.write_all(resp.as_bytes()).unwrap();
    });
    let client = reqwest::blocking::Client::new();
    let form = refresh_form("CID", "RT-DEAD");
    let err = exchange_code_blocking(&client, &format!("http://127.0.0.1:{port}/token"), &form)
        .unwrap_err();
    assert!(err.to_string().contains("400"), "{err}");
    assert!(err.to_string().contains("invalid_grant"), "{err}");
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
    let lb = Loopback::bind_on_port(Ipv4Addr::LOCALHOST.into(), "127.0.0.1", None)
        .await
        .unwrap();
    let port = lb.port;
    let state = new_state();
    let state2 = state.clone();
    let wait =
        tokio::spawn(async move { lb.wait_for_callback(&state2, Duration::from_secs(5)).await });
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
    let lb = Loopback::bind_on_port(Ipv4Addr::LOCALHOST.into(), "127.0.0.1", None)
        .await
        .unwrap();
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

// #512 — the token endpoint on login.tidal.com is behind the DataDome
// captcha wall for server-side POSTs; auth.tidal.com answers plain JSON.
// The default redirect host must be loopback: Tidal first-party client ids
// reject any non-registered redirect_uri with error 1005.
#[test]
fn tidal_defaults_target_auth_tidal_and_loopback() {
    assert_eq!(
        DEFAULT_TIDAL_TOKEN_URL,
        "https://auth.tidal.com/v1/oauth2/token"
    );
    assert_eq!(DEFAULT_TIDAL_REDIRECT_HOST, "127.0.0.1");
}
