//! Covers of the tracks of online services (#1138): the picture comes from the
//! answer that gave the list, never one request per track.

use std::io::{Read, Write};
use std::sync::{Arc, LazyLock, Mutex};

use auris_core::{Source, SourceKind};
use auris_sources::SourceBackend;
use auris_sources::tidal::TidalSource;
use auris_sources::youtube::YoutubeSource;

/// Where the covers of the whole binary are kept, set before any test reads it.
static DATA_DIR: LazyLock<()> = LazyLock::new(|| {
    let dir = std::env::temp_dir().join(format!("auris-covers-{}", uuid::Uuid::new_v4()));
    // SAFETY: every test waits here before anything reads the environment
    unsafe { std::env::set_var("AURIS_DATA_DIR", dir) };
});

const UUID: &str = "ab12cd34-1111-2222-3333-444455556666";
const PICTURE: &str =
    "https://resources.tidal.com/images/ab12cd34/1111/2222/3333/444455556666/640x640.jpg";

/// A local Tidal: answers by a part of the request line, and counts.
fn tidal(routes: Vec<(&'static str, String)>) -> (TidalSource, Arc<Mutex<Vec<String>>>) {
    LazyLock::force(&DATA_DIR);
    let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let base = format!("http://{}/v1", listener.local_addr().unwrap());
    let asked = Arc::new(Mutex::new(Vec::new()));
    let seen = asked.clone();
    std::thread::spawn(move || {
        for sock in listener.incoming() {
            let Ok(mut sock) = sock else { continue };
            let mut buf = [0u8; 16384];
            let n = sock.read(&mut buf).unwrap_or(0);
            let req = String::from_utf8_lossy(&buf[..n]);
            let line = req.lines().next().unwrap_or("").to_string();
            let found = routes.iter().find(|(part, _)| line.contains(part));
            let (status, body) = match found {
                Some((_, body)) => ("200 OK", body.as_str()),
                None => ("404 Not Found", "{}"),
            };
            seen.lock().unwrap().push(line);
            let _ = write!(
                sock,
                "HTTP/1.1 {status}\r\ncontent-type: application/json\r\ncontent-length: {}\r\nconnection: close\r\n\r\n{body}",
                body.len()
            );
        }
    });
    let source = Source {
        id: "t".into(),
        name: "Tidal".into(),
        kind: SourceKind::Tidal {
            token: Some("T".into()),
            session_id: None,
            quality: "lossless".into(),
            client_id: None,
            api_base: Some(base),
            auth_base: None,
            token_url: None,
            oauth_redirect_host: None,
            oauth_port: None,
            oauth_scope: None,
        },
        enabled: true,
    };
    (TidalSource::new(source).unwrap(), asked)
}

fn item(id: u32) -> String {
    format!(r#"{{"id":{id},"title":"t","duration":1,"album":{{"title":"a","cover":"{UUID}"}}}}"#)
}

#[test]
fn a_hundred_tracks_cost_the_one_request_of_their_list_1138() {
    let items: Vec<String> = (1000..1100).map(item).collect();
    let body = format!(r#"{{"items":[{}]}}"#, items.join(","));
    let (source, asked) = tidal(vec![("/v1/playlists/p/items", body)]);
    let runtime = tokio::runtime::Runtime::new().unwrap();
    let tracks = runtime.block_on(source.list("playlist/p")).unwrap();
    assert_eq!(tracks.len(), 100);
    for id in 1000..1100 {
        let cover = source.cover_url(&format!("track/{id}"));
        assert_eq!(cover.as_deref(), Some(PICTURE), "{id}");
    }
    assert_eq!(asked.lock().unwrap().len(), 1);
}

#[test]
fn a_track_never_listed_costs_one_request_1138() {
    let (source, asked) = tidal(vec![
        ("/v1/sessions", r#"{"countryCode":"FR"}"#.into()),
        ("/v1/tracks/77", item(77)),
        ("/v1/tracks/78", "{}".into()),
    ]);
    for _ in 0..2 {
        assert_eq!(source.cover_url("track/77").as_deref(), Some(PICTURE));
        // without a picture: asked once too
        assert_eq!(source.cover_url("track/78"), None);
    }
    let asked = asked.lock().unwrap();
    let tracks = asked.iter().filter(|r| r.contains("/v1/tracks/"));
    assert_eq!(tracks.count(), 2, "{asked:?}");
}

#[test]
fn an_address_that_is_not_a_track_id_asks_nothing_1138() {
    let (source, asked) = tidal(vec![("/", item(1))]);
    for path in ["track/1/../../users", "track/1?x=1", "track/", "album/1"] {
        assert_eq!(source.cover_url(path), None, "{path}");
    }
    assert!(asked.lock().unwrap().is_empty());
}

#[test]
fn a_video_has_the_thumbnail_of_its_id_1138() {
    LazyLock::force(&DATA_DIR);
    let source = YoutubeSource::new(Source {
        id: "y".into(),
        name: "YouTube".into(),
        kind: SourceKind::Youtube {
            quality: "auto".into(),
            music_only: true,
        },
        enabled: true,
    })
    .unwrap();
    assert_eq!(
        source.cover_url("video/dQw4w9-_XcQ").as_deref(),
        Some("https://i.ytimg.com/vi/dQw4w9-_XcQ/hqdefault.jpg")
    );
    for path in ["video/", "video/a/../b", "video/a?b", "url/https://x", ""] {
        assert_eq!(source.cover_url(path), None, "{path}");
    }
}
