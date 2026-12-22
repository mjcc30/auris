//! Minimal HTTP client for a server on this machine: one request, one JSON
//! reply, no redirect, no TLS.

use std::io::{Error, ErrorKind, Read, Result, Write};
use std::net::{SocketAddr, TcpStream};
use std::time::Duration;

const CONNECT_TIMEOUT: Duration = Duration::from_secs(2);
/// Far above any reply of the routes used here.
const MAX_REPLY: u64 = 1024 * 1024;

pub(super) struct Reply {
    pub(super) status: u16,
    /// `null` when the body is not JSON.
    pub(super) body: serde_json::Value,
}

pub(super) fn request(
    addr: SocketAddr,
    method: &str,
    path: &str,
    token: Option<&str>,
    timeout: Duration,
) -> Result<Reply> {
    let mut stream = TcpStream::connect_timeout(&addr, CONNECT_TIMEOUT)?;
    stream.set_read_timeout(Some(timeout))?;
    stream.set_write_timeout(Some(timeout))?;
    // HTTP/1.0: the server closes the connection after its reply
    let mut head = format!("{method} {path} HTTP/1.0\r\nHost: {addr}\r\nContent-Length: 0\r\n");
    if let Some(t) = token.map(str::trim).filter(|t| !t.contains(['\r', '\n'])) {
        head += &format!("Authorization: Bearer {t}\r\n");
    }
    stream.write_all((head + "\r\n").as_bytes())?;
    let mut raw = Vec::new();
    // a reset after the reply is not an error: what was read is parsed
    let read = stream.take(MAX_REPLY).read_to_end(&mut raw);
    match parse(&raw) {
        Some(reply) => Ok(reply),
        None => Err(read
            .err()
            .unwrap_or_else(|| Error::new(ErrorKind::InvalidData, "not an HTTP reply"))),
    }
}

fn parse(raw: &[u8]) -> Option<Reply> {
    let text = String::from_utf8_lossy(raw);
    let (head, body) = text.split_once("\r\n\r\n")?;
    let mut status_line = head.lines().next()?.split_whitespace();
    if !status_line.next()?.starts_with("HTTP/1.") {
        return None;
    }
    Some(Reply {
        status: status_line.next()?.parse().ok()?,
        body: serde_json::from_str(body).unwrap_or_default(),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parse_reads_the_status_and_the_json_body_896() {
        let r = parse(b"HTTP/1.0 401 Unauthorized\r\na: b\r\n\r\n{\"error\":\"no\"}").unwrap();
        assert_eq!((r.status, &r.body["error"]), (401, &"no".into()));
        let r = parse(b"HTTP/1.1 200 OK\r\n\r\n<html>").unwrap();
        assert_eq!((r.status, r.body.is_null()), (200, true));
        for other in ["", "SSH-2.0-OpenSSH\r\n\r\n", "HTTP/1.1 200 OK\r\n"] {
            assert!(parse(other.as_bytes()).is_none(), "{other}");
        }
    }

    #[test]
    fn request_sends_the_token_and_no_line_break_896() {
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let addr = listener.local_addr().unwrap();
        // echoes the request head as a JSON string
        std::thread::spawn(move || {
            for mut s in listener.incoming().flatten() {
                let mut buf = [0u8; 1024];
                let n = s.read(&mut buf).unwrap_or(0);
                let head = serde_json::json!(String::from_utf8_lossy(&buf[..n]));
                let _ = write!(s, "HTTP/1.0 200 OK\r\n\r\n{head}");
            }
        });
        let send = |token| {
            let r = request(addr, "POST", "/x", token, Duration::from_secs(5)).unwrap();
            r.body.as_str().unwrap().to_string()
        };
        let head = send(Some(" abc "));
        assert!(head.starts_with("POST /x HTTP/1.0\r\n"), "{head}");
        assert!(head.contains(&format!("Host: {addr}\r\n")), "{head}");
        assert!(head.contains("Authorization: Bearer abc\r\n"), "{head}");
        assert!(!send(None).contains("Authorization"));
        assert!(!send(Some("a\r\nX-Evil: 1")).contains("X-Evil"));
    }
}
