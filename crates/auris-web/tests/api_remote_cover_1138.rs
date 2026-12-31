//! Integration tests (#1138): the picture of a track of an online service is
//! fetched like any address Auris did not write itself. A fake service gives
//! the address, local servers answer it.

#[allow(dead_code)] // shared with the #1134 tests, which use all of it
mod play_common;

use play_common::*;

use auris_core::SourceKind;

const COVER: &str = "/api/browse/cover";
const TRACK: &str = "src://s/track/1";

/// A server on 127.0.0.1 that answers every request with a redirect.
fn redirects_to(location: &str) -> String {
    use std::io::{Read, Write};
    let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let base = format!("http://{}", listener.local_addr().unwrap());
    let answer = format!(
        "HTTP/1.1 302 Found\r\nLocation: {location}\r\nContent-Length: 0\r\nConnection: close\r\n\r\n"
    );
    std::thread::spawn(move || {
        for sock in listener.incoming() {
            let mut sock = sock.unwrap();
            let _ = sock.read(&mut [0u8; 4096]);
            let _ = sock.write_all(answer.as_bytes());
        }
    });
    base
}

#[tokio::test]
async fn a_remote_cover_address_is_checked_as_any_fetched_one_1138() {
    let server = Server::start(SourceKind::Deezer).await;
    // a blocked host: refused before any request
    let metadata = "http://metadata.google.internal/computeMetadata/v1/";
    for (url, says) in [
        (metadata.to_string(), "métadonnées"),
        (redirects_to(metadata), "redirect"),
    ] {
        server.covers_at(&url);
        let (status, body) = server.get(COVER, "uri", TRACK).await;
        assert_eq!(status, 500, "{url}: {body}");
        let error = body["error"].as_str().unwrap_or("");
        assert!(error.contains(says), "{url}: {error}");
    }
}

#[tokio::test]
async fn a_remote_cover_is_read_up_to_the_size_of_a_file_cover_1138() {
    const MAX: usize = 15 * 1024 * 1024;
    let huge: &'static str = Box::leak("x".repeat(MAX + 1024).into_boxed_str());
    let fake = Fake::start(&[("/huge", huge)]);
    let server = Server::start(SourceKind::Deezer).await;
    server.covers_at(&format!("{}/huge", fake.base));
    let cover = server.bytes(COVER, "uri", TRACK).await;
    assert_eq!(cover.len(), MAX);
}
