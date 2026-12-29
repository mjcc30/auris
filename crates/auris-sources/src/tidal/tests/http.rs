//! TidalClient behaviour against minimal mock servers.

use super::super::json::get_u64;
use super::*;

/// Minimal std HTTP server with two endpoints: the API answers 401 once
/// then 200, the token endpoint answers a new access token (without
/// refresh_token -> the merge must keep the old one).
fn mock_api_with_refresh() -> (String, String, std::path::PathBuf) {
    use std::io::{Read, Write};
    let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let port = listener.local_addr().unwrap().port();
    let api_hits = std::sync::Arc::new(std::sync::atomic::AtomicUsize::new(0));
    let api_hits2 = api_hits.clone();
    std::thread::spawn(move || {
        for stream in listener.incoming() {
            let mut stream = stream.unwrap();
            let mut buf = vec![0u8; 16384];
            let n = stream.read(&mut buf).unwrap();
            let req = String::from_utf8_lossy(&buf[..n]).to_string();
            let line = req.lines().next().unwrap_or("").to_string();
            let (body, code) = if line.starts_with("POST /token") {
                assert!(req.contains("grant_type=refresh_token"), "{req}");
                assert!(req.contains("refresh_token=RT-OLD"), "{req}");
                (
                    r#"{"access_token":"AT-NEW","token_type":"Bearer","expires_in":3600}"#
                        .to_string(),
                    200,
                )
            } else if line.starts_with("GET /api/sessions") {
                let hit = api_hits2.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
                if hit == 0 {
                    (r#"{"userMessage":"Token expired"}"#.to_string(), 401)
                } else {
                    (r#"{"userId":42,"countryCode":"FR"}"#.to_string(), 200)
                }
            } else {
                (r#"{"userMessage":"not found"}"#.to_string(), 404)
            };
            let resp = format!(
                "HTTP/1.1 {code} X\r\ncontent-type: application/json\r\ncontent-length: {}\r\nconnection: close\r\n\r\n{}",
                body.len(),
                body
            );
            stream.write_all(resp.as_bytes()).unwrap();
        }
    });
    // session initiale avec refresh_token
    let dir = std::env::temp_dir().join(format!("auris-tidal-refresh-{}", std::process::id()));
    let path = crate::oauth::session_path(&dir, "t1").unwrap();
    crate::oauth::save_session(
        &path,
        &crate::oauth::OAuthTokens {
            access_token: "AT-OLD".into(),
            refresh_token: Some("RT-OLD".into()),
            token_type: "Bearer".into(),
            expires_in: Some(3600),
            scope: None,
            obtained_at: 1000,
            qobuz_user_auth_token: None,
            qobuz_app_id: None,
            qobuz_app_secret: None,
        },
    )
    .unwrap();
    (
        format!("http://127.0.0.1:{port}/api"),
        format!("http://127.0.0.1:{port}/token"),
        path,
    )
}

#[test]
fn get_retries_once_after_refresh_on_401() {
    let (api_base, token_url, session_file) = mock_api_with_refresh();
    let mut c = client();
    c.api_base = api_base;
    c.token = std::sync::Arc::new(std::sync::Mutex::new("AT-OLD".to_string()));
    c.refresh = Some(RefreshCtx {
        session_path: session_file.clone(),
        client_id: "CID".into(),
        token_url,
    });
    // 1er appel : 401 -> refresh -> retry 200
    let body = c.get("/sessions", &[]).unwrap();
    assert_eq!(get_u64(&body, "userId"), Some(42));
    // the in-memory token was renewed
    assert_eq!(c.token.lock().unwrap().as_str(), "AT-NEW");
    // the persisted session holds the new access token AND the old refresh (RFC 6749 merge)
    let saved = crate::oauth::load_session(&session_file).unwrap();
    assert_eq!(saved.access_token, "AT-NEW");
    assert_eq!(saved.refresh_token.as_deref(), Some("RT-OLD"));
    std::fs::remove_dir_all(session_file.parent().unwrap().parent().unwrap()).ok();
}

#[test]
fn get_without_refresh_token_reports_reconnect() {
    use std::io::{Read, Write};
    let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let port = listener.local_addr().unwrap().port();
    std::thread::spawn(move || {
        for stream in listener.incoming() {
            let mut stream = stream.unwrap();
            let mut buf = vec![0u8; 16384];
            let _ = stream.read(&mut buf).unwrap();
            let body = r#"{"userMessage":"Token expired"}"#;
            let resp = format!(
                "HTTP/1.1 401 X\r\ncontent-type: application/json\r\ncontent-length: {}\r\nconnection: close\r\n\r\n{}",
                body.len(),
                body
            );
            stream.write_all(resp.as_bytes()).unwrap();
        }
    });
    let mut c = client();
    c.api_base = format!("http://127.0.0.1:{port}/api");
    // pas de RefreshCtx -> pas de renouvellement possible
    let err = c.get("/sessions", &[]).unwrap_err();
    let msg = err.to_string();
    assert!(msg.contains("401"), "{msg}");
    assert!(msg.contains("Connecter"), "{msg}");
}

#[test]
fn v2_base_derivation() {
    let mut c = client();
    c.api_base = "https://api.tidal.com/v1".into();
    assert_eq!(c.v2_base(), "https://api.tidal.com/v2");
    c.api_base = "http://nas:9000/api".into();
    assert_eq!(c.v2_base(), "http://nas:9000/api/v2");
}

#[test]
fn user_id_and_country_come_from_sessions() {
    let c = mock_tidal(&[("/v1/sessions", 200, ME)]);
    assert_eq!(c.user_id().unwrap(), "42");
    assert_eq!(c.country_code(), "FR");
}
