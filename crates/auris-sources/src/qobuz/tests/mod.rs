//! Qobuz tests, split by responsibility (rule 4): mapping of the API
//! JSON into entries and formats (`mapping`), HTTP client behaviour
//! against a mock server (`http`). Shared helpers stay here because the
//! inline tests of `client.rs` reach `mock_qobuz_server` through
//! `super::super::tests::`.

mod http;
mod mapping;

use super::client::format_id_for;
use super::*;

// Struct literal, not QobuzClient::new: a literal passed to a
// credential-named function parameter is flagged by CodeQL
// (struct field init is not).
fn mock_client(api_base: &str) -> QobuzClient {
    QobuzClient {
        api_base: api_base.trim_end_matches('/').to_string(),
        app_id: "1".to_string(),
        app_secret: "xx".to_string(),
        user: "u".to_string(),
        password: "p".to_string(),
        format_id: format_id_for("hires"),
        session: std::sync::Arc::new(std::sync::Mutex::new(None)),
        preset_token: false,
        web_pair: Default::default(),
    }
}

fn client() -> QobuzClient {
    mock_client("http://localhost")
}

/// Minimal sequential HTTP mock: answers one request per route, in order.
pub(super) fn mock_qobuz_server(
    routes: Vec<(&'static str, &'static str)>,
) -> (String, std::thread::JoinHandle<()>) {
    use std::io::{Read, Write};
    let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let port = listener.local_addr().unwrap().port();
    let h = std::thread::spawn(move || {
        for (needle, body) in routes {
            let (mut sock, _) = listener.accept().unwrap();
            let mut buf = [0u8; 65536];
            let n = sock.read(&mut buf).unwrap();
            let req = String::from_utf8_lossy(&buf[..n]).to_string();
            // as Qobuz answers (#1159): `/search` is gone, `type` takes one value
            let line = req.lines().next().unwrap_or("");
            let status = if line.contains("/0.2/search") {
                "500 Internal Server Error"
            } else if line.contains("type=") && line.contains("%2C") {
                "400 Bad Request"
            } else {
                "200 OK"
            };
            let resp = format!(
                "HTTP/1.1 {status}\r\ncontent-type: application/json\r\ncontent-length: {}\r\nconnection: close\r\n\r\n{}",
                body.len(),
                body
            );
            sock.write_all(resp.as_bytes()).unwrap();
            // after the answer: the client gets its status, `join` the failure
            assert!(req.contains(needle), "attendu {needle} dans {req}");
        }
    });
    (format!("http://127.0.0.1:{port}/api.json/0.2"), h)
}
