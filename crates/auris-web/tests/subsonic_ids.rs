//! Integration tests of what the Subsonic answers point to (#926, #854):
//! album and artist ids, dates, response keys, error codes and byte ranges.

use std::path::{Path, PathBuf};
use std::sync::Arc;

use auris_core::{Source, Track};
use auris_library::Library;
use auris_player::PlayerEngine;
use auris_sources::SourcesManager;
use auris_updater::{Updater, UpdaterConfig};
use auris_web::{AppState, router};
use serde_json::{Value, json};

/// About one second of silent MP3 with title, artist, album, album artist,
/// track and disc tags (ID3v2.3).
fn write_mp3(path: &Path, tags: [&str; 6]) {
    let mut frames = Vec::new();
    for (id, text) in ["TIT2", "TPE1", "TALB", "TPE2", "TRCK", "TPOS"]
        .iter()
        .zip(tags)
    {
        frames.extend_from_slice(id.as_bytes());
        frames.extend_from_slice(&(text.len() as u32 + 1).to_be_bytes());
        frames.extend_from_slice(&[0, 0, 0]);
        frames.extend_from_slice(text.as_bytes());
    }
    let len = frames.len();
    let mut file = b"ID3\x03\0\0\0\0".to_vec();
    file.extend_from_slice(&[(len >> 7) as u8, (len & 0x7f) as u8]);
    file.extend_from_slice(&frames);
    for _ in 0..40 {
        // MPEG-1 layer III, 128 kbit/s, 44.1 kHz: 417 bytes per frame
        let end = file.len() + 417;
        file.extend_from_slice(&[0xff, 0xfb, 0x90, 0x00]);
        file.resize(end, 0);
    }
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    std::fs::write(path, file).unwrap();
}

struct Server {
    http: reqwest::Client,
    base: String,
    library: Arc<Library>,
    music: PathBuf,
    source: String,
}

impl Server {
    /// A scanned library: an album, a two-disc album tagged one title per
    /// disc, and a compilation where "Guest" only appears on a track.
    async fn start() -> Self {
        let root = std::env::temp_dir().join(format!("auris-subid-{}", uuid::Uuid::new_v4()));
        let music = root.join("music");
        for (file, tags) in [
            ("one/1.mp3", ["One 1", "Alpha", "One", "Alpha", "1", "1"]),
            ("one/2.mp3", ["One 2", "Alpha", "One", "Alpha", "2", "1"]),
            (
                "live/1.mp3",
                ["Live 1", "Beta", "Live, Disc 1", "Beta", "1", "1"],
            ),
            (
                "live/2.mp3",
                ["Live 2", "Beta", "Live, Disc 2", "Beta", "1", "2"],
            ),
            (
                "hits/1.mp3",
                ["Hit 1", "Alpha", "Hits", "Various", "1", "1"],
            ),
            (
                "hits/2.mp3",
                ["Hit 2", "Guest", "Hits", "Various", "2", "1"],
            ),
        ] {
            write_mp3(&music.join(file), tags);
        }
        let src = Source::new_local("local1", music.to_str().unwrap());
        let sources = Arc::new(SourcesManager::new(vec![src.clone()]).unwrap());
        let library = Arc::new(Library::open(&root.join("db"), sources.clone()).unwrap());
        let engine = PlayerEngine::start(sources.clone(), None, 80, false);
        let updater = Arc::new(Updater::new(UpdaterConfig {
            repo_owner: "mjcc30".into(),
            repo_name: "auris".into(),
            bin_name: "auris".into(),
            current_version: "0.1.0".into(),
            auto_check: false,
            ..Default::default()
        }));
        let state = AppState::new(engine, library.clone(), sources, updater, root);
        // the infos route would ask the real service
        state.settings.write().unwrap().musicbrainz.enabled = false;
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let base = format!("http://{}", listener.local_addr().unwrap());
        tokio::spawn(async move {
            axum::serve(listener, router(state)).await.unwrap();
        });
        let s = Self {
            http: reqwest::Client::new(),
            base,
            library,
            music,
            source: src.id,
        };
        s.scan().await;
        assert_eq!(s.library.track_count(), 6);
        s
    }

    async fn scan(&self) {
        self.http
            .post(format!("{}/api/library/scan", self.base))
            .json(&json!({ "source_id": self.source }))
            .send()
            .await
            .unwrap()
            .error_for_status()
            .unwrap();
        while self.library.scan_status().running {
            tokio::time::sleep(std::time::Duration::from_millis(20)).await;
        }
        assert_eq!(self.library.scan_status().errors, 0);
        // the scan thread drops the memos right after `running`
        self.library.invalidate();
    }

    async fn rest(&self, method: &str, params: &[(&str, &str)]) -> Value {
        let r = self
            .http
            .get(format!("{}/rest/{method}.view?f=json&u=test", self.base))
            .query(params)
            .send()
            .await
            .unwrap();
        let r: Value = r.json().await.unwrap();
        r["subsonic-response"].clone()
    }

    async fn ok(&self, method: &str, params: &[(&str, &str)]) -> Value {
        let r = self.rest(method, params).await;
        assert_eq!(r["status"], "ok", "{method} {params:?}: {r}");
        r
    }

    fn track(&self, title: &str) -> Track {
        let mut found = self.library.tracks();
        found.retain(|t| t.title == title);
        found.remove(0)
    }

    /// `stream` with a `Range` header: status, `Content-Range` and body.
    async fn range(&self, id: &str, range: &str) -> (u16, Option<String>, Vec<u8>) {
        let r = self
            .http
            .get(format!("{}/rest/stream.view?id={id}", self.base))
            .header("range", range)
            .send()
            .await
            .unwrap();
        let content_range = r
            .headers()
            .get("content-range")
            .map(|v| v.to_str().unwrap().to_string());
        let status = r.status().as_u16();
        (status, content_range, r.bytes().await.unwrap().to_vec())
    }
}

fn list<'a>(v: &'a Value, pointer: &str) -> &'a Vec<Value> {
    let list = v.pointer(pointer).and_then(Value::as_array);
    list.unwrap_or_else(|| panic!("no list at {pointer}: {v}"))
}

#[tokio::test]
async fn every_song_leads_to_its_album_and_artist_926() {
    let s = Server::start().await;
    let ids: Vec<String> = s.library.tracks().into_iter().map(|t| t.id).collect();
    s.library.create_playlist("All", ids.clone()).unwrap();
    let playlist = s.library.playlists()[0].id.clone();
    let star: Vec<(&str, &str)> = ids.iter().map(|id| ("id", id.as_str())).collect();
    s.ok("star", &star).await;

    let mut answers = vec![
        (s.ok("search3", &[]).await, "/searchResult3/song"),
        (
            s.ok("getPlaylist", &[("id", &playlist)]).await,
            "/playlist/entry",
        ),
        (s.ok("getStarred", &[]).await, "/starred/song"),
        (s.ok("getStarred2", &[]).await, "/starred2/song"),
        (s.ok("getRandomSongs", &[]).await, "/randomSongs/song"),
    ];
    for (answer, pointer) in &answers {
        assert_eq!(list(answer, pointer).len(), 6, "{pointer}");
    }
    for album in s.library.albums() {
        answers.push((s.ok("getAlbum", &[("id", &album.id)]).await, "/album/song"));
    }
    answers.push((s.ok("getSong", &[("id", &ids[0])]).await, "/song"));

    for (answer, pointer) in &answers {
        let one = answer.pointer(pointer).unwrap();
        for song in one.as_array().unwrap_or(&vec![one.clone()]) {
            let id = song["albumId"].as_str().unwrap();
            assert_eq!(song["parent"], id, "{pointer}");
            let r = s.ok("getAlbum", &[("id", id)]).await;
            assert_eq!(r["album"]["id"], id);
            let songs = list(&r, "/album/song");
            assert!(songs.iter().any(|x| x["id"] == song["id"]), "{pointer}");

            if song["artist"] == "Guest" {
                // no artist entry: no id rather than one that leads nowhere
                assert!(song.get("artistId").is_none(), "{pointer}");
                continue;
            }
            let id = song["artistId"].as_str().unwrap();
            let r = s.ok("getArtist", &[("id", id)]).await;
            assert_eq!(r["artist"]["name"], song["artist"], "{pointer}");
        }
    }
    // both discs are one album
    let live = s.ok("getSong", &[("id", &s.track("Live 2").id)]).await;
    let id = live["song"]["albumId"].as_str().unwrap();
    let live = s.ok("getAlbum", &[("id", id)]).await;
    assert_eq!(list(&live, "/album/song").len(), 2);
}

#[tokio::test]
async fn every_album_leads_to_its_artist_926() {
    let s = Server::start().await;
    let r = s.ok("getAlbumList2", &[]).await;
    let albums = list(&r, "/albumList2/album");
    assert_eq!(albums.len(), 3);
    for album in albums {
        let id = album["artistId"].as_str().unwrap();
        let r = s.ok("getArtist", &[("id", id)]).await;
        assert_eq!(r["artist"]["name"], album["artist"]);
        assert!(
            list(&r, "/artist/album")
                .iter()
                .any(|a| a["id"] == album["id"])
        );
    }
}

#[tokio::test]
async fn a_track_outside_the_index_has_no_ids_926() {
    let s = Server::start().await;
    let mut t = Track::new("http://127.0.0.1/a.mp3".into(), "http".into());
    t.finalize_keys();
    s.library.upsert_track(&t).unwrap();
    let r = s.ok("getSong", &[("id", &t.id)]).await;
    for key in ["albumId", "parent", "artistId"] {
        assert!(r["song"].get(key).is_none(), "{key}: {r}");
    }
}

#[tokio::test]
async fn the_album_of_a_song_can_be_starred_926() {
    let s = Server::start().await;
    let r = s.ok("search3", &[("query", "One 1")]).await;
    let id = r["searchResult3"]["song"][0]["albumId"].as_str().unwrap();
    s.ok("star", &[("albumId", id)]).await;
    let starred = s.ok("getStarred2", &[]).await;
    assert_eq!(starred["starred2"]["album"][0]["name"], "One");
}

#[tokio::test]
async fn album_lists_answer_under_their_own_key_926() {
    let s = Server::start().await;
    let album = s.library.albums()[0].id.clone();
    s.ok("star", &[("albumId", &album)]).await;
    for (kind, count) in [("alphabeticalByName", 3), ("starred", 1), ("frequent", 0)] {
        for (method, key, other) in [
            ("getAlbumList", "albumList", "albumList2"),
            ("getAlbumList2", "albumList2", "albumList"),
        ] {
            let r = s.ok(method, &[("type", kind)]).await;
            assert_eq!(list(&r, &format!("/{key}/album")).len(), count);
            assert!(r.get(other).is_none(), "{method} {kind}: {r}");
        }
    }
}

#[tokio::test]
async fn created_is_the_first_date_in_the_library_926() {
    let s = Server::start().await;
    for (title, added_at) in [("One 1", 1_700_000_000), ("One 2", 1_600_000_000)] {
        let mut t = s.track(title);
        t.added_at = added_at;
        s.library.upsert_track(&t).unwrap();
    }
    // a rescan keeps the date of a track already indexed
    s.scan().await;
    let id = s.track("One 1").id;
    let r = s.ok("getSong", &[("id", &id)]).await;
    assert_eq!(r["song"]["created"], "2023-11-14T22:13:20Z");

    // an album was added with its first track, on every route
    let album = r["song"]["albumId"].as_str().unwrap();
    s.ok("star", &[("albumId", album)]).await;
    let artist = r["song"]["artistId"].as_str().unwrap();
    for (method, params, pointer) in [
        ("getAlbum", vec![("id", album)], "/album"),
        ("getArtist", vec![("id", artist)], "/artist/album/0"),
        ("getStarred2", vec![], "/starred2/album/0"),
        ("search3", vec![("query", "One")], "/searchResult3/album/0"),
        (
            "getAlbumList2",
            vec![("type", "starred")],
            "/albumList2/album/0",
        ),
    ] {
        let r = s.ok(method, &params).await;
        let created = r.pointer(pointer).map(|a| &a["created"]);
        assert_eq!(created, Some(&json!("2020-09-13T12:26:40Z")), "{method}");
    }
}

/// v0.8.0 kept the title as it is in the key of an album.
#[tokio::test]
async fn an_index_of_v0_8_0_shows_its_albums_943() {
    let s = Server::start().await;
    for mut t in s.library.tracks() {
        if t.album == "One" {
            t.album = "One (Deluxe Edition)".into();
        }
        let names = (t.album_artist.to_lowercase(), t.album.to_lowercase());
        t.album_key = format!("{}|{}", names.0, names.1);
        s.library.upsert_track(&t).unwrap();
        // the infos route must not ask Wikipedia
        s.library.bio_set(&t.artist_key, "Bio").unwrap();
    }
    // no track of this source: only makes the entries, as a start does
    s.library.purge_source("none").unwrap();

    let r = s.ok("getAlbumList2", &[]).await;
    let albums = list(&r, "/albumList2/album");
    // two discs, two entries until a scan
    assert_eq!(albums.len(), 4);
    for album in albums {
        assert!(album["created"].is_string(), "{album}");
        let id = album["id"].as_str().unwrap();
        let r = s.ok("getAlbum", &[("id", id)]).await;
        assert_eq!(list(&r, "/album/song").len(), 2, "{album}");
    }
    for old_key in [true, false] {
        let mut t = s.track("One 1");
        if !old_key {
            t.finalize_keys();
            s.library.upsert_track(&t).unwrap();
        }
        let r = s.http.get(format!("{}/api/infos/{}", s.base, t.id)).send();
        let infos: Value = r.await.unwrap().json().await.unwrap();
        let title = &infos["album_info"]["title"];
        assert_eq!(title, "One (Deluxe Edition)", "{old_key}");
    }
}

#[tokio::test]
async fn unknown_ids_answer_error_70_926() {
    let s = Server::start().await;
    for method in [
        "getSong",
        "getAlbum",
        "getArtist",
        "scrobble",
        "stream",
        "download",
        "getCoverArt",
    ] {
        let r = s.rest(method, &[("id", "nope")]).await;
        assert_eq!(r["error"]["code"], 70, "{method}: {r}");
        let r = s.rest(method, &[]).await;
        assert_eq!(r["error"]["code"], 10, "{method}: {r}");
    }
    let r = s
        .rest("scrobble", &[("id", "nope"), ("submission", "false")])
        .await;
    assert_eq!(r["error"]["code"], 70);
    let id = s.track("One 1").id;
    s.ok("scrobble", &[("id", &id), ("submission", "false")])
        .await;
    assert!(s.library.history(10).is_empty());
    s.ok("scrobble", &[("id", &id)]).await;
    assert_eq!(s.library.history(10).len(), 1);
}

#[tokio::test]
async fn ranges_stay_inside_the_file_854() {
    let s = Server::start().await;
    let id = s.track("One 1").id;
    let file = s.music.join("one/1.mp3");
    let bytes = std::fs::read(&file).unwrap();
    let len = bytes.len();
    let part = |from: usize, to: usize| {
        let header = format!("bytes {from}-{to}/{len}");
        (206, Some(header), bytes[from..=to].to_vec())
    };
    let refused = |len: usize| (416, Some(format!("bytes */{len}")), Vec::new());
    let whole = (200, None, bytes.clone());

    for (range, want) in [
        ("bytes=0-".to_string(), part(0, len - 1)),
        ("bytes=10-19".into(), part(10, 19)),
        (format!("bytes={}-", len - 1), part(len - 1, len - 1)),
        (format!("bytes=5-{}", len + 10), part(5, len - 1)),
        ("bytes=-500".into(), part(len - 500, len - 1)),
        (format!("bytes=-{}", len + 1), part(0, len - 1)),
        (format!("bytes={len}-"), refused(len)),
        (format!("bytes={len}-{}", len + 5), refused(len)),
        ("bytes=-0".into(), refused(len)),
        // invalid, several ranges or another unit: ignored
        ("bytes=5-2".into(), whole.clone()),
        ("bytes=0-1,4-5".into(), whole.clone()),
        ("octets=0-1".into(), whole),
    ] {
        assert_eq!(s.range(&id, &range).await, want, "{range}");
    }

    std::fs::write(&file, b"").unwrap();
    for range in ["bytes=0-", "bytes=0-0", "bytes=7-9", "bytes=-0"] {
        assert_eq!(s.range(&id, range).await, refused(0), "{range}");
    }
    // satisfiable, but an empty file has no byte to put in a Content-Range
    let empty = (200, None, Vec::new());
    assert_eq!(s.range(&id, "bytes=-500").await, empty);
}
