//! #580 — Qobuz playback end to end against a local mock: pasted token, no
//! app secret, so the signing pair is read from the web player bundle, the
//! signed `track/getFileUrl` is checked like Qobuz does (400 on a bad
//! `request_sig`), then the stream URL it returns is played.

use std::io::{Read, Write};

use auris_core::{AudioFormat, Source, SourceKind};
use auris_sources::SourceBackend;
use auris_sources::oauth::{OAuthTokens, save_session, session_path};
use auris_sources::qobuz::QobuzSource;
use md5::{Digest, Md5};

// Synthetic web player bundle (dummy values, same shape as the real one):
// app id 111222333, Berlin seed + info + extras decode to KEY.
const BUNDLE_JS: &str = concat!(
    r#"production:{api:{appId:"111222333",appSecret:"ffffffffffffffffffffffffffffffff"}}"#,
    r#"c.initialSeed("AAAA",window.utimezone.london):c.initialSeed("MDEyMzQ1Nj",window.utimezone.berlin)"#,
    r#"name:"Europe/London",info:"BBBB",extras:"CCCC"},{name:"Europe/Berlin","#,
    r#"info:"c4OWFiY2RlZjAxMjM0NT",extras:"Y3ODlhYmNkZWY=XXXXXXXXXXXXXXXXXXXXXXXXXXXXXXXXXXXXXXXXXXXX"}"#,
);
const KEY: &str = "0123456789abcdef0123456789abcdef";
const STREAM: &[u8] = b"fLaC-not-really-audio-but-the-exact-bytes-the-mock-served";

fn query_param<'a>(path: &'a str, key: &str) -> &'a str {
    path.split_once('?')
        .map(|(_, q)| q)
        .unwrap_or("")
        .split('&')
        .find_map(|kv| kv.strip_prefix(key)?.strip_prefix('='))
        .unwrap_or("")
}

/// `track/getFileUrl` as Qobuz answers it: 400 unless the app id and the md5
/// `request_sig` match the web player pair.
fn get_file_url(path: &str, app_id: &str, base: &str) -> (&'static str, String) {
    let (track, format, ts) = (
        query_param(path, "track_id"),
        query_param(path, "format_id"),
        query_param(path, "request_ts"),
    );
    let expected: String = Md5::digest(format!(
        "trackgetFileUrlformat_id{format}intentstreamtrack_id{track}{ts}{KEY}"
    ))
    .iter()
    .map(|b| format!("{b:02x}"))
    .collect();
    if app_id != "111222333" || query_param(path, "request_sig") != expected {
        return (
            "400 Bad Request",
            r#"{"status":"error","code":400,"message":"Invalid Request Signature parameter (request_sig)"}"#.into(),
        );
    }
    (
        "200 OK",
        format!(
            r#"{{"track_id":{track},"format_id":7,"url":"{base}/stream/{track}.flac","sampling_rate":96,"bit_depth":24}}"#
        ),
    )
}

/// Mock of www.qobuz.com/api.json/0.2 and of the web player pages it serves
/// under the same base (a custom `api_base` serves both, see `signer`).
fn spawn_mock() -> String {
    let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let origin = format!("http://{}", listener.local_addr().unwrap());
    let base = format!("{origin}/api.json/0.2");
    let api = base.clone();
    std::thread::spawn(move || {
        for sock in listener.incoming() {
            let Ok(mut sock) = sock else { continue };
            let mut buf = [0u8; 16384];
            let n = sock.read(&mut buf).unwrap_or(0);
            let req = String::from_utf8_lossy(&buf[..n]).to_string();
            let path = req.split(' ').nth(1).unwrap_or("").to_string();
            let app_id = req
                .lines()
                .find_map(|l| {
                    l.to_ascii_lowercase()
                        .strip_prefix("x-app-id:")
                        .map(|v| v.trim().to_string())
                })
                .unwrap_or_default();
            let route = path.strip_prefix("/api.json/0.2").unwrap_or(&path);
            let (status, body): (&str, Vec<u8>) = match route.split('?').next().unwrap_or("") {
                "/login" => (
                    "200 OK",
                    br#"<script src="/resources/1.0.0-a001/bundle.js"></script>"#.to_vec(),
                ),
                "/resources/1.0.0-a001/bundle.js" => ("200 OK", BUNDLE_JS.into()),
                "/user/get" => ("200 OK", br#"{"id":42}"#.to_vec()),
                "/track/getFileUrl" => {
                    let (s, b) = get_file_url(route, &app_id, &origin);
                    (s, b.into_bytes())
                }
                "/stream/77.flac" => ("200 OK", STREAM.to_vec()),
                _ => ("404 Not Found", b"{}".to_vec()),
            };
            let head = format!(
                "HTTP/1.1 {status}\r\ncontent-type: application/json\r\ncontent-length: {}\r\nconnection: close\r\n\r\n",
                body.len()
            );
            let _ = sock.write_all(head.as_bytes());
            let _ = sock.write_all(&body);
        }
    });
    api
}

/// Token-mode source: no user/password, the pasted token (and an optional
/// app secret override) live in `<data-dir>/oauth/q1.json`.
fn token_source(tag: &str, app_secret: Option<String>) -> QobuzSource {
    let dir = std::env::temp_dir().join(format!("auris-qobuz-mock-{tag}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let tokens = OAuthTokens {
        access_token: String::new(),
        refresh_token: None,
        token_type: String::new(),
        expires_in: None,
        scope: None,
        obtained_at: 1,
        qobuz_user_auth_token: Some(["mock", "-token"].concat()),
        qobuz_app_id: None,
        qobuz_app_secret: app_secret,
    };
    save_session(&session_path(&dir, "q1").unwrap(), &tokens).unwrap();
    let src = Source {
        id: "q1".into(),
        name: "Qobuz".into(),
        kind: SourceKind::Qobuz {
            user: String::new(),
            password: String::new(),
            quality: "hires".into(),
            app_id: None,
            app_secret: None,
            api_base: Some(spawn_mock()),
        },
        enabled: true,
    };
    let source = QobuzSource::new_with_data_dir(src, Some(&dir)).unwrap();
    let _ = std::fs::remove_dir_all(&dir);
    source
}

#[tokio::test(flavor = "multi_thread")] // open_url is blocking (dedicated worker)
async fn token_mode_signs_with_the_bundle_pair_and_plays_the_stream_580() {
    let source = token_source("ok", None);

    let (_, format) = source.test_track("77").await.unwrap();
    assert_eq!(
        format,
        Some(AudioFormat::Pcm {
            sample_rate: 96000,
            bits: 24,
            channels: 2,
            codec: Some(auris_core::Codec::Flac)
        })
    );

    let mut reader = source.open("track/77").await.unwrap();
    let mut got = Vec::new();
    reader.read_to_end(&mut got).unwrap();
    assert_eq!(got, STREAM);
}

#[tokio::test(flavor = "multi_thread")]
async fn wrong_signing_key_is_rejected_by_the_mock_580() {
    // Negative control: the mock really checks the signature.
    let source = token_source("bad-key", Some("f".repeat(32)));
    let err = source.test_track("77").await.unwrap_err().to_string();
    assert!(err.contains("request_sig"), "{err}");
}
