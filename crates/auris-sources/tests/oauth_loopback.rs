//! OAuth redirect listener: the redirect URI advertises the configured host
//! (#512) and the callback is parsed and checked against the state.
//!
//! The tests listen on 127.0.0.1 only: a socket on every interface makes the
//! Windows firewall prompt for each new test binary (#706).

use std::net::{IpAddr, Ipv4Addr};

use auris_sources::oauth::{CALLBACK_PATH, Loopback};
use tokio::io::{AsyncReadExt, AsyncWriteExt};

const LOCAL: IpAddr = IpAddr::V4(Ipv4Addr::LOCALHOST);

#[tokio::test]
async fn bind_on_uses_given_host() {
    let lb = Loopback::bind_on_port(LOCAL, "127.0.0.1", None)
        .await
        .unwrap();
    assert_eq!(
        lb.redirect_uri,
        format!("http://127.0.0.1:{}{CALLBACK_PATH}", lb.port)
    );
}

#[tokio::test]
async fn callback_roundtrip_returns_code_and_state() {
    let lb = Loopback::bind_on_port(LOCAL, "127.0.0.1", None)
        .await
        .unwrap();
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
    let lb = Loopback::bind_on_port(LOCAL, "127.0.0.1", None)
        .await
        .unwrap();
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
    let tmp = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let port = tmp.local_addr().unwrap().port();
    drop(tmp);
    let lb = Loopback::bind_on_port(LOCAL, "127.0.0.1", Some(port))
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
    let blocker = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let port = blocker.local_addr().unwrap().port();
    let lb = Loopback::bind_on_port(LOCAL, "localhost", Some(port))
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
    let lb = Loopback::bind_on_port(LOCAL, "127.0.0.1", None)
        .await
        .unwrap();
    assert!(lb.port > 0);
    assert!(lb.redirect_uri.starts_with("http://127.0.0.1:"));
    assert!(lb.redirect_uri.ends_with(CALLBACK_PATH));
}
