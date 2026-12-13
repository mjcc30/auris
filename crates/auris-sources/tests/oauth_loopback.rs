//! Loopback redirect listener must be reachable from any device on the LAN
//! (#290): the redirect_uri advertises the machine LAN IP, not 127.0.0.1,
//! so authorizing from a phone/PC browser still lands back on Auris.

use auris_sources::oauth::{CALLBACK_PATH, Loopback};
use tokio::io::{AsyncReadExt, AsyncWriteExt};

#[test]
fn lan_ipv4_is_a_valid_ipv4_or_none() {
    if let Some(ip) = auris_sources::oauth::lan_ipv4() {
        assert!(
            ip.parse::<std::net::Ipv4Addr>().is_ok(),
            "lan_ipv4 doit être une IPv4: {ip}"
        );
    } // None = no network: fall back to 127.0.0.1
}

#[tokio::test]
async fn bind_advertises_lan_redirect_uri() {
    let lb = Loopback::bind().await.unwrap();
    assert!(lb.redirect_uri.ends_with(CALLBACK_PATH));
    let host = lb
        .redirect_uri
        .trim_start_matches("http://")
        .split(':')
        .next()
        .unwrap();
    // 127.0.0.1 allowed (fallback), otherwise a real LAN IP
    let lan = auris_sources::oauth::lan_ipv4();
    assert!(
        host == "127.0.0.1" || lan.as_deref() == Some(host),
        "host={host} lan={lan:?}"
    );
}

#[tokio::test]
async fn bind_on_uses_given_host() {
    let lb = Loopback::bind_on("127.0.0.1").await.unwrap();
    assert_eq!(
        lb.redirect_uri,
        format!("http://127.0.0.1:{}{CALLBACK_PATH}", lb.port)
    );
}

#[tokio::test]
async fn callback_roundtrip_returns_code_and_state() {
    let lb = Loopback::bind_on("127.0.0.1").await.unwrap();
    let port = lb.port;
    let wait = tokio::spawn(async move {
        lb.wait_for_callback("st-123", std::time::Duration::from_secs(5))
            .await
    });
    let mut sock = tokio::net::TcpStream::connect(("127.0.0.1", port))
        .await
        .unwrap();
    sock.write_all(b"GET /callback?code=abc123&state=st-123 HTTP/1.1\r\nHost: x\r\n\r\n")
        .await
        .unwrap();
    let mut buf = Vec::new();
    sock.read_to_end(&mut buf).await.unwrap();
    let resp = String::from_utf8_lossy(&buf);
    assert!(resp.starts_with("HTTP/1.1 200"), "resp: {resp}");
    assert!(resp.contains("Connexion"), "page de confirmation: {resp}");

    let params = wait.await.unwrap().unwrap();
    assert_eq!(params.code, "abc123");
    assert_eq!(params.state, "st-123");
}

#[tokio::test]
async fn callback_rejects_state_mismatch() {
    let lb = Loopback::bind_on("127.0.0.1").await.unwrap();
    let port = lb.port;
    let wait = tokio::spawn(async move {
        lb.wait_for_callback("st-attendu", std::time::Duration::from_secs(5))
            .await
    });
    let mut sock = tokio::net::TcpStream::connect(("127.0.0.1", port))
        .await
        .unwrap();
    sock.write_all(b"GET /callback?code=abc&state=st-pirate HTTP/1.1\r\nHost: x\r\n\r\n")
        .await
        .unwrap();
    let _ = sock.read_to_end(&mut Vec::new()).await;
    let err = wait.await.unwrap().unwrap_err();
    assert!(err.to_string().contains("state"), "err: {err}");
}

// #512 — Tidal only accepts redirect URIs registered on the developer-portal
// app (loopback 127.0.0.1/localhost, fixed port), so the listener must be
// able to bind a preferred port and fall back to an ephemeral one.
#[tokio::test]
async fn bind_on_port_uses_preferred_port_when_free() {
    let tmp = std::net::TcpListener::bind("0.0.0.0:0").unwrap();
    let port = tmp.local_addr().unwrap().port();
    drop(tmp);
    let lb = Loopback::bind_on_port("127.0.0.1", Some(port))
        .await
        .unwrap();
    assert_eq!(lb.port, port);
    assert_eq!(
        lb.redirect_uri,
        format!("http://127.0.0.1:{port}{CALLBACK_PATH}")
    );
}

#[tokio::test]
async fn bind_on_port_falls_back_to_ephemeral_when_busy() {
    let blocker = std::net::TcpListener::bind("0.0.0.0:0").unwrap();
    let port = blocker.local_addr().unwrap().port();
    let lb = Loopback::bind_on_port("localhost", Some(port))
        .await
        .unwrap();
    assert_ne!(lb.port, port);
    assert_eq!(
        lb.redirect_uri,
        format!("http://localhost:{}{CALLBACK_PATH}", lb.port)
    );
}

#[tokio::test]
async fn bind_on_port_without_preferred_uses_ephemeral() {
    let lb = Loopback::bind_on_port("127.0.0.1", None).await.unwrap();
    assert!(lb.port > 0);
    assert!(lb.redirect_uri.starts_with("http://127.0.0.1:"));
    assert!(lb.redirect_uri.ends_with(CALLBACK_PATH));
}
