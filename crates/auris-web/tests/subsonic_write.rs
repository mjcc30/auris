//! Integration tests of the Subsonic writes (#840): multi-id `star`/`unstar`,
//! `starred` attribute, `getStarred`, playlist create/update/delete.
//! Every write is cross-checked through the REST API.

use std::sync::Arc;

use auris_core::Source;
use auris_library::Library;
use auris_player::PlayerEngine;
use auris_sources::SourcesManager;
use auris_updater::{Updater, UpdaterConfig};
use auris_web::{AppState, router};
use serde_json::{Value, json};

/// Minimal valid WAV: 44.1 kHz, 16-bit stereo, silent.
fn write_test_wav(path: &std::path::Path, secs: u32) {
    let data_len = 44100 * 4 * secs;
    let mut w =
        b"RIFF----WAVEfmt \x10\0\0\0\x01\0\x02\0\x44\xac\0\0\x10\xb1\x02\0\x04\0\x10\0data----"
            .to_vec();
    w[4..8].copy_from_slice(&(36 + data_len).to_le_bytes());
    w[40..44].copy_from_slice(&data_len.to_le_bytes());
    w.resize(44 + data_len as usize, 0);
    std::fs::write(path, w).unwrap();
}

struct Server {
    http: reqwest::Client,
    base: String,
    library: Arc<Library>,
    /// Track ids of t1.wav, t2.wav and t3.wav (1, 2 and 3 seconds long).
    tracks: Vec<String>,
    album: String,
    artist: String,
}

impl Server {
    /// Server on a scanned library of three tracks, one album, one artist.
    async fn start(token: Option<&str>) -> Self {
        let root = std::env::temp_dir().join(format!("auris-subw-{}", uuid::Uuid::new_v4()));
        let music = root.join("music");
        std::fs::create_dir_all(&music).unwrap();
        for n in 1..=3 {
            write_test_wav(&music.join(format!("t{n}.wav")), n);
        }
        let src = Source::new_local("local1", music.to_str().unwrap());
        let sources = Arc::new(SourcesManager::new(vec![src.clone()]).unwrap());
        let library = Arc::new(Library::open(&root.join("db"), sources.clone()).unwrap());
        let engine = PlayerEngine::start(sources.clone(), None, 80, false);
        let updater = Arc::new(Updater::new(UpdaterConfig {
            auto_check: false,
            ..Default::default()
        }));
        let state = AppState::new(engine, library.clone(), sources, updater, root);
        let settings = state.settings.clone();
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let base = format!("http://{}", listener.local_addr().unwrap());
        tokio::spawn(async move {
            axum::serve(listener, router(state)).await.unwrap();
        });

        let http = reqwest::Client::new();
        http.post(format!("{base}/api/library/scan"))
            .json(&json!({ "source_id": src.id }))
            .send()
            .await
            .unwrap()
            .error_for_status()
            .unwrap();
        for _ in 0..200 {
            if library.tracks().len() == 3 && !library.artists().is_empty() {
                break;
            }
            tokio::time::sleep(std::time::Duration::from_millis(50)).await;
        }
        let mut tracks = library.tracks();
        tracks.sort_by(|a, b| a.uri.cmp(&b.uri));
        assert_eq!(tracks.len(), 3);
        settings.write().unwrap().system.access_token = token.map(str::to_string);
        Self {
            album: library.albums()[0].id.clone(),
            artist: library.artists()[0].id.clone(),
            tracks: tracks.into_iter().map(|t| t.id).collect(),
            http,
            base,
            library,
        }
    }

    /// `/rest/{method}` with the given parameters, inner response object.
    async fn rest(&self, method: &str, params: &[(&str, &str)]) -> Value {
        let r = self
            .http
            .get(format!("{}/rest/{method}.view?f=json&u=test", self.base))
            .query(params)
            .send()
            .await
            .unwrap();
        assert_eq!(r.status(), 200);
        let r: Value = r.json().await.unwrap();
        r["subsonic-response"].clone()
    }

    async fn ok(&self, method: &str, params: &[(&str, &str)]) -> Value {
        let r = self.rest(method, params).await;
        assert_eq!(r["status"], "ok", "{method} {params:?}: {r}");
        r
    }

    async fn error(&self, method: &str, params: &[(&str, &str)]) -> u64 {
        let r = self.rest(method, params).await;
        assert_eq!(r["status"], "failed", "{method} {params:?}: {r}");
        r["error"]["code"].as_u64().unwrap()
    }

    /// `GET /api/{path}`, to cross-check what the Subsonic call wrote.
    async fn api(&self, path: &str) -> Value {
        let url = format!("{}/api/{path}", self.base);
        self.http
            .get(url)
            .send()
            .await
            .unwrap()
            .json()
            .await
            .unwrap()
    }

    /// Playlist name and track ids as the REST API serves them.
    async fn api_playlist(&self, id: &str) -> (String, Vec<String>) {
        let r = self.api(&format!("playlists/{id}")).await;
        let name = r["playlist"]["name"].as_str().unwrap().to_string();
        (name, ids(&r["tracks"]))
    }

    async fn api_favorites(&self) -> Value {
        self.api("favorites").await
    }
}

fn ids(list: &Value) -> Vec<String> {
    list.as_array()
        .unwrap()
        .iter()
        .map(|e| e["id"].as_str().unwrap().to_string())
        .collect()
}

#[tokio::test]
async fn star_and_unstar_handle_every_id() {
    let s = Server::start(None).await;
    let [a, b, c] = [&s.tracks[0], &s.tracks[1], &s.tracks[2]];

    s.ok("star", &[("id", a), ("id", b)]).await;
    assert_eq!(s.api_favorites().await["tracks"], json!([a, b]));

    // a repeated or already starred id stays starred, all three kinds at once
    s.ok(
        "star",
        &[
            ("id", b),
            ("id", c),
            ("id", c),
            ("albumId", &s.album),
            ("artistId", &s.artist),
        ],
    )
    .await;
    assert_eq!(
        s.api_favorites().await,
        json!({ "tracks": [a, b, c], "albums": [s.album], "artists": [s.artist] })
    );

    s.ok("unstar", &[("id", a), ("id", c), ("albumId", &s.album)])
        .await;
    assert_eq!(
        s.api_favorites().await,
        json!({ "tracks": [b], "albums": [], "artists": [s.artist] })
    );
}

#[tokio::test]
async fn star_in_a_form_post_reads_the_query_and_the_body() {
    let s = Server::start(None).await;
    let r: Value = s
        .http
        .post(format!(
            "{}/rest/star.view?f=json&id={}",
            s.base, s.tracks[0]
        ))
        .form(&[("id", &s.tracks[1]), ("id", &s.tracks[2])])
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    assert_eq!(r["subsonic-response"]["status"], "ok");
    assert_eq!(s.api_favorites().await["tracks"], json!(s.tracks));
}

#[tokio::test]
async fn star_errors_change_nothing() {
    let s = Server::start(None).await;
    assert_eq!(s.error("star", &[]).await, 10);
    let known = s.tracks[0].as_str();
    for unknown in ["id", "albumId", "artistId"] {
        let params = [("id", known), (unknown, "nope")];
        assert_eq!(s.error("star", &params).await, 70, "{unknown}");
    }
    assert_eq!(s.api_favorites().await["tracks"], json!([]));

    // a favorite whose track left the library can still be removed
    s.library
        .toggle_favorite(auris_core::FavKind::Track, "gone")
        .unwrap();
    s.ok("unstar", &[("id", "gone")]).await;
    assert_eq!(s.api_favorites().await["tracks"], json!([]));
}

#[tokio::test]
async fn starred_attribute_present_only_on_favorites() {
    let s = Server::start(None).await;
    let [a, b] = [&s.tracks[0], &s.tracks[1]];
    let song = async |id: &str| s.ok("getSong", &[("id", id)]).await["song"].clone();
    let album = async || s.ok("getAlbum", &[("id", &s.album)]).await["album"].clone();
    let artist = async || s.ok("getArtist", &[("id", &s.artist)]).await["artist"].clone();

    assert!(song(a).await.get("starred").is_none());
    assert!(album().await.get("starred").is_none());
    assert!(artist().await.get("starred").is_none());

    s.ok(
        "star",
        &[("id", a), ("albumId", &s.album), ("artistId", &s.artist)],
    )
    .await;

    // a valid ISO 8601 date: typed clients parse it
    let starred = song(a).await["starred"].as_str().unwrap().to_string();
    chrono::DateTime::parse_from_rfc3339(&starred).unwrap();
    assert!(song(b).await.get("starred").is_none());

    let al = album().await;
    assert!(al["starred"].is_string());
    for entry in al["song"].as_array().unwrap() {
        assert_eq!(entry.get("starred").is_some(), entry["id"] == json!(a));
    }
    let ar = artist().await;
    assert!(ar["starred"].is_string());
    assert!(ar["album"][0]["starred"].is_string());

    // lists and search carry it too
    let r = s.ok("getAlbumList2", &[]).await;
    assert!(r["albumList2"]["album"][0]["starred"].is_string());
    let r = s.ok("getAlbumList2", &[("type", "starred")]).await;
    assert!(r["albumList2"]["album"][0]["starred"].is_string());
    let r = s.ok("getArtists", &[]).await;
    assert!(r["artists"]["index"][0]["artist"][0]["starred"].is_string());
    let r = s.ok("search3", &[("query", "t1")]).await;
    assert!(r["searchResult3"]["song"][0]["starred"].is_string());
    let r = s.ok("getRandomSongs", &[]).await;
    let songs = r["randomSongs"]["song"].as_array().unwrap();
    assert_eq!(songs.iter().filter(|c| c["starred"].is_string()).count(), 1);
}

#[tokio::test]
async fn get_starred_has_the_content_of_get_starred2() {
    let s = Server::start(None).await;
    s.ok(
        "star",
        &[
            ("id", &s.tracks[0]),
            ("id", &s.tracks[2]),
            ("albumId", &s.album),
            ("artistId", &s.artist),
        ],
    )
    .await;
    let v1 = s.ok("getStarred", &[]).await["starred"].clone();
    let v2 = s.ok("getStarred2", &[]).await["starred2"].clone();
    assert_eq!((&v1["song"], &v1["artist"]), (&v2["song"], &v2["artist"]));
    assert_eq!(ids(&v2["album"]), [&*s.album]);
    assert_eq!(ids(&v1["song"]), [&*s.tracks[0], &*s.tracks[2]]);
    assert_eq!(ids(&v1["album"]), [&*s.album]);
    assert_eq!(ids(&v1["artist"]), [&*s.artist]);
    for kind in ["song", "album", "artist"] {
        assert!(v1[kind][0]["starred"].is_string(), "{kind}");
    }
    // v1 albums are `Child` entries: title and isDir are required
    assert_eq!(v1["album"][0]["title"], v1["album"][0]["name"]);
    assert_eq!(v1["album"][0]["isDir"], true);
}

#[tokio::test]
async fn create_then_replace_a_playlist() {
    let s = Server::start(None).await;
    let [a, b, c] = [&s.tracks[0], &s.tracks[1], &s.tracks[2]];

    let r = s
        .ok(
            "createPlaylist",
            &[("name", "Été & co"), ("songId", b), ("songId", a)],
        )
        .await;
    let p = &r["playlist"];
    let id = p["id"].as_str().unwrap().to_string();
    assert_eq!(p["name"], "Été & co");
    assert_eq!(p["songCount"], 2);
    assert_eq!(p["duration"], 3);
    assert_eq!(ids(&p["entry"]), [&**b, &**a]);
    chrono::DateTime::parse_from_rfc3339(p["created"].as_str().unwrap()).unwrap();
    assert_eq!(
        s.api_playlist(&id).await,
        ("Été & co".to_string(), vec![b.clone(), a.clone()])
    );
    let list = s.ok("getPlaylists", &[]).await["playlists"]["playlist"][0].clone();
    assert_eq!(list["songCount"], 2);
    assert_eq!(list["duration"], 3);

    // playlistId: the content is replaced, the name kept
    let r = s
        .ok("createPlaylist", &[("playlistId", &id), ("songId", c)])
        .await;
    assert_eq!(r["playlist"]["id"], id);
    assert_eq!(ids(&r["playlist"]["entry"]), [&**c]);
    assert_eq!(
        s.api_playlist(&id).await,
        ("Été & co".to_string(), vec![c.clone()])
    );
    // with a name, renamed too
    s.ok("createPlaylist", &[("playlistId", &id), ("name", "New")])
        .await;
    assert_eq!(s.api_playlist(&id).await, ("New".to_string(), vec![]));
    assert_eq!(s.library.playlists().len(), 1);
}

#[tokio::test]
async fn form_post_keeps_accents_in_the_name() {
    let s = Server::start(None).await;
    let r: Value = s
        .http
        .post(format!("{}/rest/createPlaylist.view", s.base))
        .form(&[("f", "json"), ("name", "Été à 100 %")])
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    assert_eq!(r["subsonic-response"]["playlist"]["name"], "Été à 100 %");
}

#[tokio::test]
async fn update_adds_and_removes_in_one_call() {
    let s = Server::start(None).await;
    let [a, b, c] = [&s.tracks[0], &s.tracks[1], &s.tracks[2]];
    // "gone" is not in the library: clients never see it, so it has no index
    let id = s
        .library
        .create_playlist("Mix", vec!["gone".into(), a.clone(), b.clone(), a.clone()])
        .unwrap()
        .id;

    // indexes refer to the list before the change: [a, b, a]
    let r = s
        .ok(
            "updatePlaylist",
            &[
                ("playlistId", &id),
                ("name", "Mix 2"),
                ("comment", "ignored"),
                ("public", "true"),
                ("songIdToAdd", c),
                ("songIdToAdd", b),
                ("songIndexToRemove", "0"),
                ("songIndexToRemove", "1"),
            ],
        )
        .await;
    assert!(r.get("playlist").is_none());
    let want = vec![a.clone(), c.clone(), b.clone()];
    let (name, content) = s.api_playlist(&id).await;
    assert_eq!((name.as_str(), &content), ("Mix 2", &want));
    // the entry the client cannot see is kept
    assert_eq!(s.library.playlist(&id).unwrap().0.track_ids[0], "gone");

    // name alone: the content does not move
    s.ok("updatePlaylist", &[("playlistId", &id), ("name", "Mix 3")])
        .await;
    assert_eq!(s.api_playlist(&id).await, ("Mix 3".to_string(), want));
}

#[tokio::test]
async fn delete_a_playlist() {
    let s = Server::start(None).await;
    let r = s.ok("createPlaylist", &[("name", "Bye")]).await;
    let id = r["playlist"]["id"].as_str().unwrap();
    s.ok("deletePlaylist", &[("id", id)]).await;
    assert!(s.library.playlists().is_empty());
    assert_eq!(s.error("deletePlaylist", &[("id", id)]).await, 70);
}

#[tokio::test]
async fn playlist_errors_change_nothing() {
    let s = Server::start(None).await;
    let a = s.tracks[0].as_str();
    let id = &s
        .library
        .create_playlist("Mix", vec![a.to_string()])
        .unwrap()
        .id;
    for (method, params, code) in [
        ("createPlaylist", vec![], 10),
        ("createPlaylist", vec![("songId", a)], 10),
        ("createPlaylist", vec![("name", "x"), ("songId", "no")], 70),
        ("createPlaylist", vec![("playlistId", "no")], 70),
        ("updatePlaylist", vec![("name", "x")], 10),
        ("updatePlaylist", vec![("playlistId", "no")], 70),
        (
            "updatePlaylist",
            vec![("playlistId", id), ("name", "x"), ("songIdToAdd", "no")],
            70,
        ),
        (
            "updatePlaylist",
            vec![("playlistId", id), ("songIndexToRemove", "1")],
            70,
        ),
        (
            "updatePlaylist",
            vec![("playlistId", id), ("songIndexToRemove", "-1")],
            0,
        ),
        ("deletePlaylist", vec![], 10),
        ("deletePlaylist", vec![("id", "no")], 70),
        ("getPlaylist", vec![("id", "no")], 70),
    ] {
        assert_eq!(s.error(method, &params).await, code, "{method} {params:?}");
    }
    assert_eq!(s.library.playlists().len(), 1);
    assert_eq!(s.api_playlist(id).await.1, [a]);
}

#[tokio::test]
async fn smart_playlist_content_is_read_only() {
    let s = Server::start(None).await;
    let a = s.tracks[0].as_str();
    let rules = serde_json::from_value(json!({
        "rules": [{ "field": "duration_secs", "op": "gt", "value": 0 }]
    }))
    .unwrap();
    let id = &s.library.create_smart_playlist("Smart", rules).unwrap().id;

    for (method, params) in [
        (
            "createPlaylist",
            [("playlistId", id.as_str()), ("songId", a)],
        ),
        ("updatePlaylist", [("playlistId", id), ("songIdToAdd", a)]),
        (
            "updatePlaylist",
            [("playlistId", id), ("songIndexToRemove", "0")],
        ),
    ] {
        assert_eq!(s.error(method, &params).await, 50, "{method} {params:?}");
    }
    let p = s.library.playlist(id).unwrap().0;
    assert!(p.rules.is_some() && p.track_ids.is_empty());

    // rename and delete are allowed, as in the REST API
    s.ok("updatePlaylist", &[("playlistId", id), ("name", "S2")])
        .await;
    let p = s.library.playlist(id).unwrap().0;
    assert!(p.rules.is_some() && p.name == "S2");
    s.ok("deletePlaylist", &[("id", id)]).await;
}

#[tokio::test]
async fn writes_refused_without_valid_credentials() {
    let s = Server::start(Some("sesame")).await;
    let a = s.tracks[0].as_str();
    let id = &s.library.create_playlist("Mix", vec![]).unwrap().id;
    for (method, params) in [
        ("star", vec![("id", a)]),
        ("getStarred", vec![]),
        ("createPlaylist", vec![("name", "x")]),
        ("updatePlaylist", vec![("playlistId", id), ("name", "x")]),
        ("deletePlaylist", vec![("id", id)]),
    ] {
        assert_eq!(s.error(method, &params).await, 40, "{method}");
        let mut wrong = params.clone();
        wrong.push(("p", "nope"));
        assert_eq!(s.error(method, &wrong).await, 40, "{method}");
    }
    assert!(s.library.favorites().tracks.is_empty());
    assert_eq!(s.library.playlist(id).unwrap().0.name, "Mix");

    s.ok("star", &[("p", "sesame"), ("id", a)]).await;
    assert_eq!(s.library.favorites().tracks, [a]);
}
