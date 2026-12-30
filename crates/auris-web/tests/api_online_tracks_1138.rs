//! Integration tests (#1138): the title, artist, album, number and duration of
//! a track of an online service, queued with its folder or asked for alone
//! from the list just shown. Tidal answers from a local HTTP server, YouTube
//! from a fake yt-dlp, a fake service stands for Deezer and Jamendo.

#[allow(dead_code)] // shared with the #1134 tests, which use all of it
mod play_common;

use play_common::*;

use auris_core::SourceKind;
use serde_json::{Value, json};

const ITEMS: &str = r#"{"items":[
    {"type":"track","item":{"id":30,"title":"Third","duration":200,"trackNumber":3,"artist":{"name":"A"},"album":{"id":5,"title":"Alb"}}},
    {"type":"track","item":{"id":10,"title":"First","version":"Live","duration":190,"trackNumber":1,"artist":null,"artists":[{"name":"B"}],"album":{"id":5,"title":"Alb"}}}]}"#;
const FOUND: &str = r#"{"tracks":{"items":[
    {"id":99,"title":"Found","duration":100,"trackNumber":7,"artist":{"name":"C"},"album":{"title":"Elsewhere"}}]}}"#;

async fn tidal() -> (Server, Fake) {
    let fake = Fake::start(&[("/v1/albums/5/items", ITEMS), ("/v1/search", FOUND)]);
    let server = Server::start(SourceKind::Tidal {
        token: Some("T".into()),
        session_id: None,
        quality: "lossless".into(),
        client_id: None,
        api_base: Some(format!("{}/v1", fake.base)),
        auth_base: None,
        token_url: None,
        oauth_redirect_host: None,
        oauth_port: None,
        oauth_scope: None,
    })
    .await;
    (server, fake)
}

/// Title, artist, album, number and duration of a queued track.
fn tags(t: &Value) -> Value {
    json!([
        t["title"],
        t["artist"],
        t["album"],
        t["track_number"],
        t["duration_secs"]
    ])
}

#[tokio::test]
async fn a_tidal_album_is_queued_with_its_tags_1138() {
    let (server, _fake) = tidal().await;
    let t = server.plays("src://s/album/5", &["30", "10"]).await;
    assert_eq!(tags(&t[0]), json!(["Third", "A", "Alb", 3, 200.0]));
    assert_eq!(tags(&t[1]), json!(["First (Live)", "B", "Alb", 1, 190.0]));
}

#[tokio::test]
async fn one_track_of_a_list_keeps_what_the_list_said_1138() {
    let (server, fake) = tidal().await;
    server.get("/api/browse", "uri", "src://s/album/5").await;
    let asked = fake.asked().len();
    // the page sends the line of the list as the title
    let body = json!({"uri":"src://s/track/30","title":"3. A — Third (03:20)"});
    let (status, answer) = server.post("/api/queue/add", body).await;
    assert_eq!(status, 200, "{answer}");
    assert_eq!(
        tags(&answer["queue"][0]),
        json!(["Third", "A", "Alb", 3, 200.0])
    );
    assert_eq!(fake.asked().len(), asked, "no request for a listed track");
}

#[tokio::test]
async fn a_track_found_by_the_search_has_its_tags_1138() {
    let (server, _fake) = tidal().await;
    server.get("/api/library/search", "q", "found").await;
    let t = server.plays("src://s/track/99", &["99"]).await;
    assert_eq!(tags(&t[0]), json!(["Found", "C", "Elsewhere", 7, 100.0]));
}

#[tokio::test]
async fn one_track_of_a_deezer_or_jamendo_list_has_its_tags_1138() {
    let jamendo = SourceKind::Jamendo {
        client_id: Some("c".into()),
    };
    for kind in [SourceKind::Deezer, jamendo] {
        let server = Server::start(kind).await;
        server.fake(&[("album/1", tracks())]);
        server.get("/api/browse", "uri", "src://s/album/1").await;
        let t = server.plays("src://s/track/10", &["10"]).await;
        assert_eq!(t[0]["title"], "First");
        assert_eq!(t[0]["artist"], "A");
        assert_eq!(t[0]["album"], "Album");
    }
}

#[tokio::test]
async fn a_playlist_that_names_no_album_keeps_the_one_the_library_knows_1138() {
    let server = Server::start(SourceKind::Deezer).await;
    let mut album = tracks();
    for (e, number) in album.iter_mut().zip([3, 1, 2]) {
        e.meta.as_mut().unwrap().track_number = Some(number);
    }
    // the same tracks, as a Jamendo playlist gives them
    let mut playlist = vec![tracks()[1].clone(), tracks()[0].clone()];
    for e in &mut playlist {
        e.meta.as_mut().unwrap().album = String::new();
    }
    server.fake(&[("album/1", album), ("playlist/1", playlist)]);
    server.plays("src://s/album/1", &["30", "10", "20"]).await;
    let t = server.plays("src://s/playlist/1", &["10", "30"]).await;
    assert_eq!(tags(&t[0]), json!(["First", "A", "Album", 1, null]));
    assert_eq!(tags(&t[1]), json!(["Third", "A", "Album", 3, null]));
}

#[tokio::test]
async fn one_video_of_a_list_keeps_its_duration_1138() {
    let _ytdlp = FakeYtdlp::install();
    let server = Server::start(SourceKind::Youtube {
        quality: "auto".into(),
        music_only: true,
    })
    .await;
    let playlist = "src://s/url/https%3A%2F%2Fwww.youtube.com%2Fplaylist%3Flist%3DPL1";
    server.get("/api/browse", "uri", playlist).await;
    let t = server.plays("src://s/video/aaa", &["aaa"]).await;
    assert_eq!(t[0]["title"], "Chan — First");
    assert_eq!(t[0]["duration_secs"], 100.0);
}
