//! Integration tests (#1134): "play all", "+ queue" and "play next" on the
//! folders of the online services. Qobuz and Tidal answer from a local HTTP
//! server, YouTube from a fake yt-dlp. Deezer, Jamendo and Spotify have fixed
//! addresses: a fake service lists what theirs lists.

mod play_common;

use play_common::*;

use auris_core::SourceKind;
use auris_sources::spotify_link::{LinkKind, SpotifyLink};
use auris_sources::spotify_probe::browse_uri;
use serde_json::json;

// ---------- Qobuz ----------

const QOBUZ_ALBUM: &str = r#"{"title":"Toxicity","artist":{"name":"SOAD"},"tracks":{"items":[
    {"id":30,"title":"Prison Song","performer":{"name":"SOAD"},"track_number":1,"duration":200},
    {"id":10,"title":"Needles","performer":{"name":"SOAD"},"track_number":2,"duration":190},
    {"id":20,"title":"Deer Dance","performer":{"name":"SOAD"},"track_number":3,"duration":180}]}}"#;
const QOBUZ_PLAYLIST: &str = r#"{"name":"Mine","tracks":{"items":[
    {"id":30,"title":"Prison Song","performer":{"name":"SOAD"},"position":1,"duration":200,"album":{"title":"Toxicity"}},
    {"id":10,"title":"Needles","performer":{"name":"SOAD"},"position":2,"duration":190,"album":{"title":"Toxicity"}}]}}"#;
const QOBUZ_TRACK: &str = r#"{"id":77,"title":"Aerials","performer":{"name":"SOAD"},"duration":235,"album":{"title":"Toxicity"}}"#;

async fn qobuz() -> (Server, Fake) {
    let fake = Fake::start(&[
        ("/user/login", r#"{"user_auth_token":"T","user":{"id":42}}"#),
        ("/album/get?album_id=abc", QOBUZ_ALBUM),
        ("/playlist/get?playlist_id=99", QOBUZ_PLAYLIST),
        ("/track/get?track_id=77", QOBUZ_TRACK),
    ]);
    let server = Server::start(SourceKind::Qobuz {
        user: "u".into(),
        password: "p".into(),
        quality: "hires".into(),
        app_id: Some("1".into()),
        // set, so the signer never fetches the real web player
        app_secret: Some("xx".into()),
        api_base: Some(format!("{}/api.json/0.2", fake.base)),
    })
    .await;
    (server, fake)
}

#[tokio::test]
async fn qobuz_album_and_playlist_play_their_tracks_in_order_1134() {
    let (server, _fake) = qobuz().await;
    let t = server.plays("src://s/album/abc", &["30", "10", "20"]).await;
    assert_eq!(t[0]["artist"], "SOAD");
    assert_eq!(t[0]["album"], "Toxicity");
    assert_eq!(t[0]["duration_secs"], 200.0);
    let t = server.plays("src://s/playlist/99", &["30", "10"]).await;
    assert_eq!(t[1]["album"], "Toxicity");
}

#[tokio::test]
async fn a_track_the_service_knows_costs_one_request_1134() {
    let (server, fake) = qobuz().await;
    server.plays("src://s/track/77", &["77"]).await;
    let asked = fake.asked();
    let other: Vec<&String> = asked
        .iter()
        .filter(|r| !r.contains("/user/login") && !r.contains("getFileUrl"))
        .collect();
    assert_eq!(other.len(), 1, "{asked:?}");
    assert!(other[0].contains("/track/get?track_id=77"), "{asked:?}");
}

#[tokio::test]
async fn a_folder_of_folders_is_not_walked_and_keeps_the_queue_1134() {
    let (server, fake) = qobuz().await;
    server.plays("src://s/album/abc", &["30", "10", "20"]).await;
    let before = fake.asked().len();
    for uri in ["src://s", "src://s/discover", "src://s/magazine"] {
        server.refuses(uri, NO_TRACK).await;
    }
    assert_eq!(server.queue_ids().await, ["30", "10", "20"]);
    // the pages of folders are fixed lists: nothing was asked to the service
    let asked = fake.asked();
    let more: Vec<&String> = asked[before..]
        .iter()
        .filter(|r| !r.contains("getFileUrl"))
        .collect();
    assert!(more.is_empty(), "{more:?}");
}

#[tokio::test]
async fn a_service_that_does_not_answer_keeps_the_queue_1134() {
    let (server, _fake) = qobuz().await;
    server.plays("src://s/album/abc", &["30", "10", "20"]).await;
    server.refuses("src://s/album/gone", NOT_OPENED).await;
    assert_eq!(server.queue_ids().await, ["30", "10", "20"]);
    // nor does a playlist keep the address of the folder
    let (status, body) = server
        .post(
            "/api/playlists",
            json!({"name":"x","uri":"src://s/album/gone"}),
        )
        .await;
    assert_eq!(status, 400, "{body}");
    assert_eq!(body["error"], NOT_OPENED);
}

// ---------- Tidal ----------

const TIDAL_ITEMS: &str = r#"{"items":[
    {"item":{"id":30,"title":"Third","duration":200.0,"artist":{"name":"A"}},"type":"track"},
    {"item":{"id":10,"title":"First","duration":190.0,"artist":{"name":"A"}},"type":"track"},
    {"item":{"id":20,"title":"Second","duration":180.0,"artist":{"name":"A"}},"type":"track"}]}"#;

#[tokio::test]
async fn tidal_album_and_playlist_play_their_tracks_in_order_1134() {
    let fake = Fake::start(&[
        ("/v1/albums/5/items", TIDAL_ITEMS),
        ("/v1/playlists/uuid-1/items", TIDAL_ITEMS),
    ]);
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
    // Tidal entries carry a name only, which is the title played
    let t = server.plays("src://s/album/5", &["30", "10", "20"]).await;
    assert!(t[0]["title"].as_str().unwrap().contains("Third"), "{t:?}");
    server
        .plays("src://s/playlist/uuid-1", &["30", "10", "20"])
        .await;
}

// ---------- YouTube ----------

#[tokio::test]
async fn youtube_playlist_and_album_play_their_videos_in_order_1134() {
    let ytdlp = FakeYtdlp::install();
    let server = Server::start(SourceKind::Youtube {
        quality: "auto".into(),
        music_only: true,
    })
    .await;
    // an album of YouTube Music is a playlist too (`OLAK5uy_…`)
    let album = "src://s/url/https%3A%2F%2Fmusic.youtube.com%2Fplaylist%3Flist%3DOLAK5uy_x";
    let playlist = "src://s/url/https%3A%2F%2Fwww.youtube.com%2Fplaylist%3Flist%3DPL1";
    let t = server.plays(album, &["ccc", "aaa", "bbb"]).await;
    assert_eq!(t[0]["title"], "Chan — Third");
    assert_eq!(t[0]["duration_secs"], 100.0);
    server.plays(playlist, &["ccc", "aaa", "bbb"]).await;
    // one listing each: the parent of the address is never asked
    assert_eq!(ytdlp.listings(), 2);
    server.plays("src://s/video/zzz", &["zzz"]).await;
    assert_eq!(ytdlp.listings(), 2, "a video is not listed");
}

// ---------- services with a fixed address ----------

/// The three buttons on `folder`, on a fake service listing it.
async fn three_buttons(server: &Server, folder: &str) {
    let t = server.plays(folder, &["30", "10", "20"]).await;
    assert_eq!(t[0]["title"], "Third");
    assert_eq!(t[0]["artist"], "A");
    assert_eq!(t[0]["album"], "Album");
    server
        .adds(
            "/api/queue/add",
            folder,
            &["30", "10", "20", "30", "10", "20"],
        )
        .await;
    server.plays("src://s/track/1", &["1"]).await;
    server
        .adds("/api/queue/add-next", folder, &["1", "30", "10", "20"])
        .await;
}

#[tokio::test]
async fn deezer_album_and_playlist_play_their_tracks_in_order_1134() {
    let server = Server::start(SourceKind::Deezer).await;
    server.fake(&[("album/1", tracks()), ("playlist/2", tracks())]);
    three_buttons(&server, "src://s/album/1").await;
    three_buttons(&server, "src://s/playlist/2").await;
}

#[tokio::test]
async fn jamendo_album_and_playlist_play_their_tracks_in_order_1134() {
    let server = Server::start(SourceKind::Jamendo {
        client_id: Some("c".into()),
    })
    .await;
    server.fake(&[("album/96", tracks()), ("playlist/7", tracks())]);
    three_buttons(&server, "src://s/album/96").await;
    three_buttons(&server, "src://s/playlist/7").await;
}

#[tokio::test]
async fn spotify_album_and_playlist_play_their_tracks_in_order_1134() {
    let server = Server::start(SourceKind::SpotifyProbe).await;
    let link = |kind| SpotifyLink {
        kind,
        id: "4aawyAB9vmqN3uQ7FjRGTy".into(),
    };
    let album = browse_uri("s", &link(LinkKind::Album));
    let playlist = browse_uri("s", &link(LinkKind::Playlist));
    server.fake(&[
        (album.trim_start_matches("src://s/"), tracks()),
        (playlist.trim_start_matches("src://s/"), tracks()),
    ]);
    three_buttons(&server, &album).await;
    three_buttons(&server, &playlist).await;
}

#[tokio::test]
async fn an_empty_or_unanswered_folder_is_never_queued_1134() {
    let server = Server::start(SourceKind::Deezer).await;
    server.fake(&[("album/1", tracks()), ("album/2", vec![])]);
    server.plays("src://s/album/1", &["30", "10", "20"]).await;
    for (uri, says) in [
        ("src://s/album/2", NO_TRACK),
        ("src://s/album/3", NOT_OPENED),
    ] {
        for route in ["/api/player/play", "/api/queue/add", "/api/queue/add-next"] {
            let (status, body) = server.post(route, json!({ "uri": uri })).await;
            assert_eq!(
                (status, &body["error"]),
                (400, &json!(says)),
                "{route} {uri}"
            );
        }
    }
    assert_eq!(server.queue_ids().await, ["30", "10", "20"]);
    // a single track that cannot be checked is still tried
    server.plays("src://s/track/9", &["9"]).await;
}

// ---------- the other sources ----------

#[tokio::test]
async fn an_archive_page_of_items_is_not_walked_1134() {
    let fake = Fake::start(&[(
        "/advancedsearch.php",
        r#"{"response":{"docs":[{"identifier":"item-a","title":"A"},{"identifier":"item-b","title":"B"}]}}"#,
    )]);
    // SAFETY: the only test of this binary that reads or sets this variable
    unsafe { std::env::set_var("AURIS_ARCHIVE_API", &fake.base) };
    let server = Server::start(SourceKind::Archive).await;
    server.refuses("src://s/popular", NO_TRACK).await;
    let asked = fake.asked();
    assert!(!asked.iter().any(|r| r.contains("/metadata/")), "{asked:?}");
    // an item is walked as before: when it does not answer, the page says so
    for route in ["/api/player/play", "/api/queue/add", "/api/queue/add-next"] {
        let (status, body) = server.post(route, json!({"uri":"src://s/item/gone"})).await;
        assert_eq!((status, &body["error"]), (400, &json!(NO_TRACK)), "{route}");
    }
}

#[tokio::test]
async fn a_local_folder_is_still_walked_and_an_empty_one_says_so_1134() {
    let server = Server::local().await;
    server.write("music/b/2.flac");
    server.write("music/a/1.flac");
    server.write("music/empty/notes.txt");
    let t = server.wait_queue("/api/player/play", "src://s", 2).await;
    assert_eq!(t[0]["uri"], "src://s/a/1.flac");
    assert_eq!(t[1]["uri"], "src://s/b/2.flac");
    server.refuses("src://s/empty", NO_TRACK).await;
    // adding an empty folder of files adds nothing, as before (#1023)
    for route in ["/api/queue/add", "/api/queue/add-next"] {
        let (status, body) = server.post(route, json!({"uri":"src://s/empty"})).await;
        assert_eq!(status, 200, "{route}: {body}");
    }
    assert_eq!(server.queue_ids().await, ["1.flac", "2.flac"]);
}
