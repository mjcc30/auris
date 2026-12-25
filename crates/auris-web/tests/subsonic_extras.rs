//! What the apps ask besides the music (#1086): lyrics, information, similar
//! and top songs, ratings, bookmarks, radios.

use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Duration;

use auris_core::{Source, Track};
use auris_library::Library;
use auris_player::PlayerEngine;
use auris_sources::SourcesManager;
use auris_updater::{Updater, UpdaterConfig};
use auris_web::{AppState, router};
use serde_json::{Value, json};

/// A silent MP3 with `tags`: title, artist, album, genre.
fn write_mp3(path: &Path, [title, artist, album, genre]: [&str; 4]) {
    let text = |id: &str, value: &str| {
        let body = [b"\0", value.as_bytes()].concat();
        let size = (body.len() as u32).to_be_bytes();
        [id.as_bytes(), &size, &[0, 0], &body].concat()
    };
    let tags = [
        text("TIT2", title),
        text("TPE1", artist),
        text("TALB", album),
        text("TCON", genre),
    ]
    .concat();
    let n = tags.len();
    let size = [n >> 21, n >> 14, n >> 7, n].map(|b| (b & 0x7f) as u8);
    let mut silence = vec![0u8; 417];
    silence[..4].copy_from_slice(&[0xff, 0xfb, 0x90, 0x00]);
    let file = [&b"ID3\x03\0\0"[..], &size, &tags, &silence.repeat(40)].concat();
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    std::fs::write(path, file).unwrap();
}

struct Server {
    http: reqwest::Client,
    base: String,
    root: PathBuf,
    library: Arc<Library>,
    state: AppState,
}

impl Drop for Server {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.root);
    }
}

impl Server {
    /// Two albums of Alpha (Rock) and one of Beta (Jazz), no outside lookup.
    async fn start() -> Self {
        let root = std::env::temp_dir().join(format!("auris-subext-{}", uuid::Uuid::new_v4()));
        let music = root.join("music");
        for (file, tags) in [
            ("a1.mp3", ["One", "Alpha", "First", "Rock"]),
            ("a2.mp3", ["Two", "Alpha", "First", "Rock"]),
            ("a3.mp3", ["Three", "Alpha", "Second", "Rock"]),
            ("b1.mp3", ["Four", "Beta", "Other", "Jazz"]),
        ] {
            write_mp3(&music.join(file), tags);
        }
        let src = Source::new_local("local1", music.to_str().unwrap());
        let sources = Arc::new(SourcesManager::new(vec![src]).unwrap());
        let library = Arc::new(Library::open(&root.join("db"), sources.clone()).unwrap());
        let engine = PlayerEngine::start(sources.clone(), None, 80, false);
        let updater = Arc::new(Updater::new(UpdaterConfig {
            auto_check: false,
            ..Default::default()
        }));
        let state = AppState::new(engine, library.clone(), sources, updater, root.clone());
        state.settings.write().unwrap().musicbrainz.enabled = false;
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let base = format!("http://{}", listener.local_addr().unwrap());
        let served = state.clone();
        tokio::spawn(async move {
            axum::serve(listener, router(served)).await.unwrap();
        });
        library.scan_all().unwrap();
        for _ in 0..200 {
            if !library.scan_status().running {
                break;
            }
            tokio::time::sleep(Duration::from_millis(50)).await;
        }
        assert_eq!(library.track_count(), 4);
        Self {
            http: reqwest::Client::new(),
            base,
            root,
            library,
            state,
        }
    }

    fn track(&self, title: &str) -> Track {
        let tracks = self.library.tracks();
        tracks.into_iter().find(|t| t.title == title).unwrap()
    }

    fn id(&self, title: &str) -> String {
        self.track(title).id
    }

    fn album(&self, title: &str) -> String {
        let albums = self.library.albums();
        albums.into_iter().find(|a| a.title == title).unwrap().id
    }

    fn artist(&self, name: &str) -> String {
        self.library.artist_id_by_name(name).unwrap()
    }

    fn set_lyrics(&self, title: &str, lyrics: &str) {
        let mut t = self.track(title);
        t.lyrics = Some(lyrics.into());
        self.library.upsert_track(&t).unwrap();
    }

    async fn rest(&self, method: &str, params: &[(&str, &str)]) -> Value {
        let url = format!("{}/rest/{method}?f=json&u=me&c=TestApp", self.base);
        let r = self.http.get(url).query(params).send().await.unwrap();
        let v: Value = r.json().await.unwrap();
        v["subsonic-response"].clone()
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
}

/// `key` of every element of `list`.
fn each<'a>(list: &'a Value, key: &str) -> Vec<&'a str> {
    let list = list.as_array().unwrap_or_else(|| panic!("{list}"));
    list.iter().map(|e| e[key].as_str().unwrap()).collect()
}

#[tokio::test]
async fn lyrics_are_sent_by_line_with_their_times() {
    let s = Server::start().await;
    s.set_lyrics("One", "[ti:One]\n[00:01.50]Hello\n[00:03.00]World\n");
    s.set_lyrics("Two", "First line\n\nSecond line\n");

    let r = s
        .ok(
            "getLyricsBySongId",
            &[("id", &s.id("One")), ("enhanced", "true")],
        )
        .await;
    let want = json!([{
        "displayArtist": "Alpha", "displayTitle": "One", "lang": "und", "synced": true,
        "line": [{ "start": 1500, "value": "Hello" }, { "start": 3000, "value": "World" }],
    }]);
    assert_eq!(r["lyricsList"]["structuredLyrics"], want);

    let r = s.ok("getLyricsBySongId", &[("id", &s.id("Two"))]).await;
    let lyrics = &r["lyricsList"]["structuredLyrics"][0];
    assert_eq!(lyrics["synced"], false);
    let want = json!([{ "value": "First line" }, { "value": "" }, { "value": "Second line" }]);
    assert_eq!(lyrics["line"], want);

    // none: an empty list
    let r = s.ok("getLyricsBySongId", &[("id", &s.id("Three"))]).await;
    assert_eq!(r["lyricsList"]["structuredLyrics"], json!([]));
    assert_eq!(s.error("getLyricsBySongId", &[("id", "nope")]).await, 70);
    assert_eq!(s.error("getLyricsBySongId", &[]).await, 10);

    let r = s
        .ok("getLyrics", &[("artist", "alpha"), ("title", "ONE")])
        .await;
    assert_eq!(
        r["lyrics"],
        json!({ "artist": "Alpha", "title": "One", "value": "Hello\nWorld" })
    );
    for params in [
        &[("artist", "Beta"), ("title", "One")][..],
        &[("title", "Three")],
        &[],
    ] {
        assert_eq!(
            s.ok("getLyrics", params).await["lyrics"],
            json!({}),
            "{params:?}"
        );
    }

    let extensions = s.ok("getOpenSubsonicExtensions", &[]).await;
    let list = extensions["openSubsonicExtensions"].as_array().unwrap();
    assert!(list.contains(&json!({ "name": "songLyrics", "versions": [1] })));

    // XML: the text of a line is the text of its element
    let url = format!("{}/rest/getLyricsBySongId?id={}", s.base, s.id("One"));
    let xml = s.http.get(url).send().await.unwrap().text().await.unwrap();
    assert!(xml.contains(r#"<line start="1500">Hello</line>"#), "{xml}");
}

#[tokio::test]
async fn information_is_what_is_already_known() {
    let s = Server::start().await;
    let (alpha, first) = (s.artist("Alpha"), s.album("First"));
    s.library.bio_set("alpha", "A band.").unwrap();

    // v1 takes a song or an album of the artist too, v2 is asked with count=0
    let song = s.id("One");
    for (method, key, id) in [
        ("getArtistInfo2", "artistInfo2", &alpha),
        ("getArtistInfo", "artistInfo", &alpha),
        ("getArtistInfo", "artistInfo", &first),
        ("getArtistInfo", "artistInfo", &song),
    ] {
        let r = s.ok(method, &[("id", id), ("count", "0")]).await;
        assert_eq!(
            r[key],
            json!({ "biography": "A band." }),
            "{method} {id}: {r}"
        );
    }
    let r = s.ok("getArtistInfo2", &[("id", &s.artist("Beta"))]).await;
    assert_eq!(r["artistInfo2"], json!({}));

    for (method, id) in [
        ("getAlbumInfo2", &first),
        ("getAlbumInfo", &first),
        ("getAlbumInfo", &song),
    ] {
        let r = s.ok(method, &[("id", id), ("count", "0")]).await;
        assert_eq!(r["albumInfo"], json!({}), "{method}: {r}");
    }
    for method in ["getArtistInfo2", "getAlbumInfo2"] {
        assert_eq!(s.error(method, &[("id", "nope")]).await, 70, "{method}");
        assert_eq!(s.error(method, &[]).await, 10, "{method}");
    }
}

#[tokio::test]
async fn similar_songs_are_songs_of_the_library() {
    let s = Server::start().await;
    let one = s.id("One");
    let r = s.ok("getSimilarSongs", &[("id", &one)]).await;
    let songs = each(&r["similarSongs"]["song"], "title");
    // the seed is left out; same artist and genre come before the rest
    assert_eq!(songs.len(), 3, "{songs:?}");
    assert_eq!(songs[2], "Four");

    for id in [s.artist("Alpha"), s.album("First")] {
        let r = s
            .ok("getSimilarSongs2", &[("id", &id), ("count", "2")])
            .await;
        assert_eq!(each(&r["similarSongs2"]["song"], "artist").len(), 2);
    }
    assert_eq!(s.error("getSimilarSongs2", &[("id", "nope")]).await, 70);
    assert_eq!(s.error("getSimilarSongs", &[]).await, 10);
}

#[tokio::test]
async fn top_songs_are_the_most_played_then_the_best_rated() {
    let s = Server::start().await;
    let (one, two, three) = (s.id("One"), s.id("Two"), s.id("Three"));
    let top = |params: Vec<(&'static str, &'static str)>| {
        let s = &s;
        async move {
            let r = s.ok("getTopSongs", &params).await;
            each(&r["topSongs"]["song"], "id")
                .iter()
                .map(|i| i.to_string())
                .collect::<Vec<_>>()
        }
    };
    // nothing played nor rated: nothing is "top"
    assert!(top(vec![("artist", "Alpha")]).await.is_empty());

    s.ok("setRating", &[("id", &one), ("rating", "5")]).await;
    for time in ["1700000000000", "1700000900000"] {
        s.ok("scrobble", &[("id", &three), ("time", time)]).await;
    }
    s.ok("scrobble", &[("id", &two)]).await;
    s.ok("scrobble", &[("id", &s.id("Four"))]).await;
    assert_eq!(
        top(vec![("artist", "alpha")]).await,
        [three.clone(), two, one]
    );
    assert_eq!(
        top(vec![("artist", "Alpha"), ("count", "1")]).await,
        [three]
    );
    assert_eq!(s.error("getTopSongs", &[]).await, 10);
}

#[tokio::test]
async fn a_rating_is_sent_back_and_zero_removes_it() {
    let s = Server::start().await;
    let (one, first, alpha) = (s.id("One"), s.album("First"), s.artist("Alpha"));
    for (id, rating) in [(&one, "4"), (&first, "3"), (&alpha, "5")] {
        s.ok("setRating", &[("id", id), ("rating", rating)]).await;
    }
    let song = s.ok("getSong", &[("id", &one)]).await;
    assert_eq!(song["song"]["userRating"], 4);
    let album = s.ok("getAlbum", &[("id", &first)]).await;
    assert_eq!(album["album"]["userRating"], 3);
    let artist = s.ok("getArtist", &[("id", &alpha)]).await;
    assert_eq!(artist["artist"]["userRating"], 5);

    s.ok("setRating", &[("id", &one), ("rating", "0")]).await;
    let song = s.ok("getSong", &[("id", &one)]).await;
    assert_eq!(song["song"].get("userRating"), None);

    for rating in ["6", "-1", "good"] {
        let params = [("id", &one[..]), ("rating", rating)];
        assert_eq!(s.error("setRating", &params).await, 0, "{rating}");
    }
    assert_eq!(
        s.error("setRating", &[("id", "nope"), ("rating", "1")])
            .await,
        70
    );
    assert_eq!(s.error("setRating", &[("id", &one)]).await, 10);
    assert_eq!(s.error("setRating", &[("rating", "1")]).await, 10);

    let user = s.ok("getUser", &[("username", "me")]).await;
    assert_eq!(user["user"]["commentRole"], true);
    assert_eq!(user["user"]["coverArtRole"], false);
}

#[tokio::test]
async fn bookmarks_keep_the_position_of_a_song() {
    let s = Server::start().await;
    let (one, two) = (s.id("One"), s.id("Two"));
    let empty = s.ok("getBookmarks", &[]).await;
    assert_eq!(empty["bookmarks"]["bookmark"], json!([]));

    s.ok("createBookmark", &[("id", &one), ("position", "11000")])
        .await;
    s.ok(
        "createBookmark",
        &[("id", &two), ("position", "5"), ("comment", "here")],
    )
    .await;
    s.ok("createBookmark", &[("id", &one), ("position", "12000")])
        .await;
    let r = s.ok("getBookmarks", &[]).await;
    let mut list = r["bookmarks"]["bookmark"].as_array().unwrap().clone();
    list.sort_by_key(|b| b["position"].as_u64());
    assert_eq!(list.len(), 2, "{r}");
    assert_eq!(list[1]["entry"]["id"], one.as_str());
    assert_eq!(list[1]["position"], 12000);
    assert_eq!(list[1]["entry"]["bookmarkPosition"], 12000);
    assert_eq!(list[1]["username"], "me");
    assert_eq!(list[0]["comment"], "here");
    for date in ["created", "changed"] {
        let value = list[0][date].as_str().unwrap();
        assert!(value.ends_with('Z'), "{date}: {value}");
    }

    s.ok("deleteBookmark", &[("id", &one)]).await;
    // an app deletes at the start of each song: none is not an error
    s.ok("deleteBookmark", &[("id", &one)]).await;
    s.ok("deleteBookmark", &[("id", "nope")]).await;
    let r = s.ok("getBookmarks", &[]).await;
    assert_eq!(r["bookmarks"]["bookmark"].as_array().unwrap().len(), 1);

    let nope = [("id", "nope"), ("position", "1")];
    assert_eq!(s.error("createBookmark", &nope).await, 70);
    assert_eq!(s.error("createBookmark", &[("id", &one)]).await, 10);
    let bad = [("id", &one[..]), ("position", "-3")];
    assert_eq!(s.error("createBookmark", &bad).await, 0);
    assert_eq!(s.error("deleteBookmark", &[]).await, 10);
}

#[tokio::test]
async fn the_radios_of_auris_are_listed() {
    let s = Server::start().await;
    std::fs::write(
        s.state.data_dir.join("radios.json"),
        r#"{"radios":[{"id":"fav-1","name":"Mine","url":"http://radio.example/live","origin":"favorite"},
            {"id":"fav-2","name":"FIP again","url":"https://icecast.radiofrance.fr/fip-hifi.aac","origin":"favorite"}]}"#,
    )
    .unwrap();
    let r = s.ok("getInternetRadioStations", &[]).await;
    let stations = &r["internetRadioStations"]["internetRadioStation"];
    let urls = each(stations, "streamUrl");
    assert_eq!(urls[0], "http://radio.example/live");
    // the same address once: the favorite, not the built-in radio
    assert!(!each(stations, "name").contains(&"FIP"), "{r}");
    assert!(each(stations, "name").contains(&"France Inter"));
    assert_eq!(each(stations, "id")[..2], ["fav-1", "fav-2"]);
}
