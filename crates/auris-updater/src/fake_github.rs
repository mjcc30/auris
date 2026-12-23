//! Stands for the GitHub API in tests: a local server on 127.0.0.1.

use std::io::{Read, Write};
use std::net::TcpListener;
use std::sync::{Arc, Mutex};

/// First line of every request received.
pub(crate) type Requests = Arc<Mutex<Vec<String>>>;

/// Answers `GET /repos/mjcc30/auris/releases/<path>` with `status` and `body`,
/// anything else with a 400. Returns the API root and the requests received.
pub(crate) fn serve(
    path: &'static str,
    status: &'static str,
    body: &'static str,
) -> (String, Requests) {
    let server = TcpListener::bind("127.0.0.1:0").unwrap();
    let base = format!("http://{}", server.local_addr().unwrap());
    let requests = Requests::default();
    let seen = requests.clone();
    std::thread::spawn(move || {
        let expected = format!("GET /repos/mjcc30/auris/releases/{path} ");
        for mut stream in server.incoming().flatten() {
            let mut request = [0u8; 4096];
            let n = stream.read(&mut request).unwrap_or(0);
            let text = String::from_utf8_lossy(&request[..n]);
            let line = text.lines().next().unwrap_or_default().to_string();
            let status = if text.starts_with(&expected) {
                status
            } else {
                "400 Bad Request"
            };
            seen.lock().unwrap().push(line);
            let _ = write!(
                stream,
                "HTTP/1.1 {status}\r\ncontent-type: application/json\r\n\
                 content-length: {}\r\nconnection: close\r\n\r\n{body}",
                body.len()
            );
        }
    });
    (base, requests)
}
