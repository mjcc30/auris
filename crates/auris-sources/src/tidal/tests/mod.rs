//! Tidal tests by subject. The shared mock server and answers stay here.

mod entries;
mod http;
mod json;
mod listing;
mod quality;
mod source;

use super::*;
use serde_json::{Value, json};

fn client() -> TidalClient {
    TidalClient::new("http://localhost", "tok", "SID", "hires")
}

/// Documented shape of a /v1/pages/* answer: rows[].modules[], items in
/// pagedList.items (wrapped {type, item}), highlights[].item, or a named
/// array (albums/tracks/...).
fn page_fixture() -> Value {
    json!({
        "title": "Top",
        "rows": [
            { "modules": [ { "type": "TRACK_LIST", "title": "Top tracks", "pagedList": { "items": [
                { "type": "TRACK", "item": { "id": 501, "title": "Song A", "trackNumber": 1, "duration": 200.0, "artist": {"name": "ArtA"}, "audioQuality": "LOSSLESS" } },
                { "id": 502, "title": "Song B", "trackNumber": 2, "duration": 180.0, "audioQuality": "HI_RES_LOSSLESS" }
            ] } } ] },
            { "modules": [ { "type": "ALBUM_LIST", "title": "Top albums", "pagedList": { "items": [
                { "type": "ALBUM", "item": { "id": 601, "title": "Album A", "artist": {"name": "ArtA"}, "numberOfTracks": 10 } }
            ] } } ] },
            { "modules": [ { "type": "HIGHLIGHT_MODULE", "highlights": [
                { "item": { "type": "ARTIST", "id": 701, "name": "Artiste H" } },
                { "item": { "type": "PLAYLIST", "uuid": "uuid-1", "title": "Mix du vendredi" } }
            ] } ] },
            { "modules": [ { "type": "VIDEO_LIST", "videos": [
                { "type": "VIDEO", "id": 801, "title": "Clip A", "duration": 210.0 }
            ] } ] }
        ]
    })
}

// ---- #514 — parity with the tidal.com web player (Home / Explore / My collection) ----

/// Minimal HTTP mock: routes are (path prefix, status, body); the request
/// line path (query stripped) is matched against the prefixes in order.
fn mock_tidal(routes: &[(&str, u16, &str)]) -> TidalClient {
    use std::io::{Read, Write};
    let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let port = listener.local_addr().unwrap().port();
    let routes: Vec<(String, u16, String)> = routes
        .iter()
        .map(|(p, c, b)| (p.to_string(), *c, b.to_string()))
        .collect();
    std::thread::spawn(move || {
        for stream in listener.incoming() {
            let mut stream = stream.unwrap();
            let mut buf = vec![0u8; 65536];
            let n = stream.read(&mut buf).unwrap();
            let req = String::from_utf8_lossy(&buf[..n]).to_string();
            let line = req.lines().next().unwrap_or("").to_string();
            let path = line
                .split_whitespace()
                .nth(1)
                .unwrap_or("")
                .split('?')
                .next()
                .unwrap_or("")
                .to_string();
            let (body, code) = routes
                .iter()
                .find(|(p, _, _)| path.starts_with(p.as_str()))
                .map(|(_, c, b)| (b.clone(), *c))
                .unwrap_or((r#"{"userMessage":"not found"}"#.to_string(), 404));
            let resp = format!(
                "HTTP/1.1 {code} X\r\ncontent-type: application/json\r\ncontent-length: {}\r\nconnection: close\r\n\r\n{}",
                body.len(),
                body
            );
            stream.write_all(resp.as_bytes()).unwrap();
        }
    });
    let mut c = client();
    c.api_base = format!("http://127.0.0.1:{port}/v1");
    c
}

/// `GET /v1/sessions` as Tidal serves it (there is no `/v1/users/me`).
const ME: &str = r#"{"sessionId":"s","userId":42,"countryCode":"FR"}"#;
const HOME_FEED_V2: &str = r#"{"uuid":"u","page":{"cursor":null},"header":{"vibes":{"items":[{"name":"For you","type":"STATIC"}]}},"items":[
        {"type":"HORIZONTAL_LIST","moduleId":"m1","title":"Popular albums","items":[
            {"type":"ALBUM","data":{"id":601,"title":"Album A","artist":{"name":"ArtA"},"numberOfTracks":10}},
            {"type":"TRACK","data":{"id":501,"title":"Song A","trackNumber":1,"duration":200.0,"artist":{"name":"ArtA"},"audioQuality":"LOSSLESS"}},
            {"type":"PLAYLIST","data":{"uuid":"uuid-1","title":"Mix du vendredi"}}
        ]}
    ]}"#;
const ACTIVITIES: &str = r#"{"activities":[
        {"followableActivity":{"album":{"id":161451880,"title":"A very chilly christmas","artists":[{"id":3840013,"name":"Chilly Gonzales"}],"type":"ALBUM","numberOfTracks":15},"activityType":"NEW_ALBUM_RELEASE"}},
        {"followableActivity":{"track":{"id":999,"title":"Song X","duration":180.0,"trackNumber":3,"artist":{"name":"ArtX"},"type":"TRACK","audioQuality":"LOSSLESS"},"activityType":"SHARED_TRACK"}}
    ]}"#;
const MIXES: &str = r#"{"items":[{"id":"mx1","title":"Daily Mix 1","mixType":"DAILY_MIX"}]}"#;
const FOLDERS: &str = r#"{"items":[
        {"trn":"trn:playlist:uuid-9","itemType":"PLAYLIST","name":"Playlist publique","data":{"uuid":"uuid-9"}},
        {"trn":"trn:folder:f9","itemType":"FOLDER","name":"Dossier 9","data":{}}
    ]}"#;
const PAGE_TOP: &str = r#"{"rows":[{"modules":[{"pagedList":{"items":[
        {"type":"TRACK","item":{"id":501,"title":"Song A","trackNumber":1,"duration":200.0,"artist":{"name":"ArtA"},"audioQuality":"LOSSLESS"}}
    ]}}]}]}"#;
