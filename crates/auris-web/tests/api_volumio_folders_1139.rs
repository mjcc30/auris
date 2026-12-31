//! Integration tests (#1139): "add to queue" and "replace and play" of the
//! Volumio API, REST and socket.io, give the tracks of a folder of an online
//! service, as the buttons of the web page do (#1134).

#[allow(dead_code)] // shared with the #1134 tests, which use all of it
mod play_common;

use play_common::*;

use auris_core::SourceKind;

const ADD: &str = "/api/v1/addToQueue";
const PLAY: &str = "/api/v1/replaceAndPlay";

/// A fake online service with an album, a slow one, an empty one, and nothing
/// else.
async fn deezer() -> Server {
    let server = Server::start(SourceKind::Deezer).await;
    server.fake(&[
        ("album/1", tracks()),
        ("album/2", vec![]),
        ("album/slow", tracks()),
    ]);
    server
}

/// The queue must become `ids` (the player is told asynchronously).
async fn queue_becomes(server: &Server, ids: &[&str]) {
    for _ in 0..100 {
        if server.queue_ids().await == ids {
            break;
        }
        tokio::time::sleep(std::time::Duration::from_millis(50)).await;
    }
    assert_eq!(server.queue_ids().await, ids);
}

/// A socket.io event of a Volumio app, sent by polling.
async fn send(server: &Server, event: serde_json::Value) {
    let packet = format!("42{event}");
    let body = format!("{}:{packet}", packet.chars().count());
    let route = "/socket.io/?EIO=3&transport=polling&sid=x";
    assert_eq!(server.send(route, body).await, 200);
}

/// An event about an address.
async fn emit(server: &Server, event: &str, uri: &str) {
    send(server, serde_json::json!([event, {"uri": uri}])).await;
}

async fn library(server: &Server) -> Vec<serde_json::Value> {
    let (status, body) = server.get("/api/library/tracks", "q", "").await;
    assert_eq!(status, 200);
    body.as_array().cloned().unwrap()
}

#[tokio::test]
async fn an_album_added_by_a_volumio_app_gives_its_tracks_1139() {
    let server = deezer().await;
    for said in [1, 2] {
        let (status, body) = server.get(ADD, "uri", "src://s/album/1").await;
        assert_eq!(status, 200, "{body}");
        let queue = body["queue"].as_array().unwrap();
        assert_eq!(queue.len(), 3 * said, "{body}");
        assert_eq!(queue[0]["title"], "Third");
        assert_eq!(queue[0]["artist"], "A");
    }
    queue_becomes(&server, &["30", "10", "20", "30", "10", "20"]).await;
}

#[tokio::test]
async fn an_album_played_by_a_volumio_app_replaces_the_queue_1139() {
    let server = deezer().await;
    server.plays("src://s/track/9", &["9"]).await;
    let (status, body) = server.get(PLAY, "uri", "src://s/album/1").await;
    assert_eq!(status, 200, "{body}");
    queue_becomes(&server, &["30", "10", "20"]).await;
    server.plays("src://s/track/9", &["9"]).await;
    let body = serde_json::json!({"uri": "src://s/album/1", "name": "A"});
    let (status, body) = server.post(PLAY, body).await;
    assert_eq!(status, 200, "{body}");
    queue_becomes(&server, &["30", "10", "20"]).await;
}

#[tokio::test]
async fn a_folder_without_a_track_leaves_the_queue_to_a_volumio_app_1139() {
    let server = deezer().await;
    server.plays("src://s/track/9", &["9"]).await;
    for route in [ADD, PLAY] {
        for (uri, says) in [
            ("src://s/album/2", NO_TRACK),
            ("src://s/album/3", NOT_OPENED),
        ] {
            let (status, body) = server.get(route, "uri", uri).await;
            assert_eq!(
                (status, body["error"].as_str()),
                (400, Some(says)),
                "{route} {uri}: {body}"
            );
        }
    }
    emit(&server, "addToQueue", "src://s/album/3").await;
    emit(&server, "replaceAndPlay", "src://s/album/2").await;
    emit(&server, "replaceAndPlay", "").await;
    // runs after the three above: once it is there, they are done
    emit(&server, "addToQueue", "src://s/album/1").await;
    queue_becomes(&server, &["9", "30", "10", "20"]).await;
}

#[tokio::test]
async fn what_a_client_sends_next_does_not_overtake_a_slow_folder_1139() {
    let server = deezer().await;
    server.plays("src://s/track/9", &["9"]).await;
    // a folder, then a track of the library: two additions, which the player
    // applies at once, so only the order of the commands decides
    emit(&server, "addToQueue", "src://s/album/slow").await;
    emit(&server, "addToQueue", "src://s/track/9").await;
    queue_becomes(&server, &["9", "30", "10", "20", "9"]).await;
}

#[tokio::test]
async fn a_play_sent_after_a_slow_folder_plays_it_1139() {
    let server = deezer().await;
    emit(&server, "addToQueue", "src://s/album/slow").await;
    send(&server, serde_json::json!(["play", 0])).await;
    queue_becomes(&server, &["30", "10", "20"]).await;
    let mut current = serde_json::Value::Null;
    for _ in 0..100 {
        let (_, state) = server.get("/api/state", "q", "").await;
        current = state["current"].clone();
        if !current.is_null() {
            break;
        }
        tokio::time::sleep(std::time::Duration::from_millis(50)).await;
    }
    assert!(!current.is_null(), "nothing was started");
}

#[tokio::test]
async fn stop_and_pause_cancel_a_play_still_listing_its_folder_1139() {
    for halt in ["stop", "pause"] {
        let server = deezer().await;
        server.plays("src://s/track/9", &["9"]).await;
        emit(&server, "replaceAndPlay", "src://s/album/slow").await;
        send(&server, serde_json::json!([halt])).await;
        // what is added still is
        emit(&server, "addToQueue", "src://s/album/slow").await;
        queue_becomes(&server, &["9", "30", "10", "20"]).await;
    }
}

#[tokio::test]
async fn a_volumio_app_records_nothing_it_cannot_play_1139() {
    let server = Server::local().await;
    for file in ["cover.jpg", "list.m3u", "a.flac"] {
        server.write(&format!("music/{file}"));
    }
    let refused = [
        "src://nope/x.flac",
        "src://s/cover.jpg",
        "src://s/list.m3u",
        "src://s/missing.flac",
    ];
    for route in [ADD, PLAY] {
        for uri in refused {
            let (status, body) = server.get(route, "uri", uri).await;
            assert_eq!(status, 400, "{route} {uri}: {body}");
        }
    }
    for uri in refused {
        emit(&server, "addToQueue", uri).await;
        emit(&server, "replaceAndPlay", uri).await;
    }
    emit(&server, "addToQueue", "src://s/a.flac").await;
    queue_becomes(&server, &["a.flac"]).await;
    let recorded = library(&server).await;
    assert_eq!(recorded.len(), 1, "{recorded:?}");
}

#[tokio::test]
async fn a_radio_source_is_queued_and_played_as_before_1139() {
    let server = Server::start(SourceKind::Radio {
        url: "http://127.0.0.1:9/live?token=secret".into(),
    })
    .await;
    let (status, body) = server.get(ADD, "uri", "src://s").await;
    assert_eq!(status, 200, "{body}");
    assert_eq!(body["queue"][0]["uri"], "src://s", "{body}");
    let (status, body) = server.get(PLAY, "uri", "src://s").await;
    assert_eq!((status, &body["uri"]), (200, &"src://s".into()), "{body}");
    assert_eq!(library(&server).await, Vec::<serde_json::Value>::new());
}

#[tokio::test]
async fn socket_io_events_give_the_tracks_of_an_album_1139() {
    let server = deezer().await;
    emit(&server, "addToQueue", "src://s/album/1").await;
    queue_becomes(&server, &["30", "10", "20"]).await;
    for event in ["replaceAndPlay", "play"] {
        server.plays("src://s/track/9", &["9"]).await;
        emit(&server, event, "src://s/album/1").await;
        queue_becomes(&server, &["30", "10", "20"]).await;
    }
}

#[tokio::test]
async fn files_and_web_radios_are_queued_and_played_as_before_1139() {
    let server = Server::local().await;
    server.write("music/b/2.flac");
    server.write("music/a/1.flac");
    let radio = "http://127.0.0.1:9/live.mp3";
    for uri in ["src://s/a/1.flac", radio] {
        let (status, body) = server.get(ADD, "uri", uri).await;
        assert_eq!(status, 200, "{body}");
    }
    queue_becomes(&server, &["1.flac", "live.mp3"]).await;
    let (status, _) = server.get(PLAY, "uri", radio).await;
    assert_eq!(status, 200);
    queue_becomes(&server, &["live.mp3"]).await;
    let (status, _) = server.get(PLAY, "uri", "src://s/b/2.flac").await;
    assert_eq!(status, 200);
    queue_becomes(&server, &["2.flac"]).await;
    // a file keeps its whole name as title, `#` and all
    server.write("music/c/Song #2.flac");
    let (_, body) = server.get(ADD, "uri", "src://s/c/Song #2.flac").await;
    let last = body["queue"].as_array().and_then(|q| q.last());
    assert_eq!(
        last.map(|t| &t["title"]),
        Some(&"Song #2.flac".into()),
        "{body}"
    );
    // an address that is neither is still refused by "add to queue"
    let (status, _) = server.get(ADD, "uri", "nothing").await;
    assert_eq!(status, 400);
}
