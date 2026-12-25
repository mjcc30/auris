//! Integration tests of what an app reads to copy the library (#1086): pages of
//! `search3`, folder shapes, album lists, year filters and fields.

use std::collections::HashSet;
use std::sync::Arc;

use auris_core::{AudioFormat, Codec, HistoryEntry, SmartRules, Track};
use auris_library::Library;
use auris_player::PlayerEngine;
use auris_sources::SourcesManager;
use auris_updater::{Updater, UpdaterConfig};
use auris_web::{AppState, router};
use serde_json::{Value, json};

struct Server {
    http: reqwest::Client,
    base: String,
    library: Arc<Library>,
}

/// A track of `album`, by `artist`; the caller sets the rest.
fn track(id: &str, artist: &str, album: &str) -> Track {
    let mut t = Track::new(format!("src://s/{id}.flac"), "s".into());
    t.id = id.into();
    t.title = format!("Song {id}");
    t.artist = artist.into();
    t.album_artist = artist.into();
    t.album = album.into();
    t.added_at = 1_000;
    t.finalize_keys();
    t
}

/// Four albums of two tracks: title, artist, year, date in the library, genre.
const ALBUMS: [(&str, &str, Option<u32>, i64, &str); 4] = [
    ("Delta", "Alpha", Some(1990), 4_000, "Rock"),
    ("Charlie", "Alpha", Some(2000), 1_000, "Rock; Jazz"),
    ("Bravo", "Beta", Some(2010), 3_000, "Pop"),
    ("Able", "Beta", None, 2_000, "Pop"),
];

fn four_albums() -> Vec<Track> {
    let mut tracks = Vec::new();
    for (title, artist, year, added_at, genre) in ALBUMS {
        for n in 1..=2 {
            let mut t = track(&format!("{title}{n}"), artist, title);
            t.track_number = Some(n);
            t.year = year;
            t.genre = Some(genre.into());
            // the first track of an album dates it
            t.added_at = added_at + i64::from(n);
            tracks.push(t);
        }
    }
    tracks
}

impl Server {
    async fn start(tracks: &[Track]) -> Self {
        let root = std::env::temp_dir().join(format!("auris-subsync-{}", uuid::Uuid::new_v4()));
        let sources = Arc::new(SourcesManager::new(Vec::new()).unwrap());
        let library = Arc::new(Library::open(&root.join("db"), sources.clone()).unwrap());
        for t in tracks {
            library.upsert_track(t).unwrap();
        }
        // no track of this source: only makes the album and artist entries
        library.purge_source("none").unwrap();
        let engine = PlayerEngine::start(sources.clone(), None, 80, false);
        let updater = Arc::new(Updater::new(UpdaterConfig {
            auto_check: false,
            ..Default::default()
        }));
        let state = AppState::new(engine, library.clone(), sources, updater, root);
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let base = format!("http://{}", listener.local_addr().unwrap());
        tokio::spawn(async move {
            axum::serve(listener, router(state)).await.unwrap();
        });
        Self {
            http: reqwest::Client::new(),
            base,
            library,
        }
    }

    async fn rest(&self, method: &str, params: &[(&str, &str)]) -> Value {
        let r = self
            .http
            .get(format!("{}/rest/{method}?f=json&u=test", self.base))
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

    async fn error(&self, method: &str, params: &[(&str, &str)]) -> Value {
        self.rest(method, params).await["error"]["code"].clone()
    }

    /// Names of the albums of a `getAlbumList2`.
    async fn albums(&self, params: &[(&str, &str)]) -> Vec<String> {
        let r = self.ok("getAlbumList2", params).await;
        strings(&r["albumList2"]["album"], "name")
    }

    /// Ids of every page of one kind of `search3`, until the first empty page.
    async fn pages(&self, query: &str, kind: &str, size: usize) -> Vec<String> {
        let mut ids = Vec::new();
        for page in 0.. {
            assert!(page < 100, "{kind}: the pages never end");
            let (size, offset) = (size.to_string(), (page * size).to_string());
            let mut params = vec![("query".to_string(), query.to_string())];
            for k in ["artist", "album", "song"] {
                let count = if k == kind { &size } else { "0" };
                params.push((format!("{k}Count"), count.to_string()));
                params.push((format!("{k}Offset"), offset.clone()));
            }
            let params: Vec<_> = params.iter().map(|(k, v)| (&**k, &**v)).collect();
            let r = self.ok("search3", &params).await["searchResult3"].take();
            for other in ["artist", "album", "song"] {
                assert!(other == kind || r[other] == json!([]), "{other}: {r}");
            }
            let found = strings(&r[kind], "id");
            if found.is_empty() {
                break;
            }
            ids.extend(found);
        }
        ids
    }
}

fn strings(list: &Value, key: &str) -> Vec<String> {
    let list = list.as_array().unwrap_or_else(|| panic!("no list: {list}"));
    let text = |v: &Value| v[key].as_str().unwrap().to_string();
    list.iter().map(text).collect()
}

fn distinct(ids: &[String]) -> usize {
    ids.iter().collect::<HashSet<_>>().len()
}

#[tokio::test]
async fn a_sync_reads_the_whole_library_once() {
    let tracks: Vec<Track> = (0..2_500)
        .map(|n| {
            track(
                &n.to_string(),
                &format!("A{}", n / 100),
                &format!("{}", n / 20),
            )
        })
        .collect();
    let s = Server::start(&tracks).await;
    // Symfonium sends two quote characters for "everything"
    for query in ["", "\"\""] {
        for (kind, size, want) in [
            ("artist", 10, 25),
            ("album", 50, 125),
            ("song", 1000, 2_500),
        ] {
            let ids = s.pages(query, kind, size).await;
            assert_eq!((ids.len(), distinct(&ids)), (want, want), "{kind} {query}");
        }
    }
}

#[tokio::test]
async fn a_search_goes_past_its_first_results() {
    let mut tracks: Vec<Track> = (0..70)
        .map(|n| {
            track(
                &format!("needle {n}"),
                &format!("Needle {n}"),
                &format!("Needle {n}"),
            )
        })
        .collect();
    tracks.push(track("other", "Other", "Other"));
    let s = Server::start(&tracks).await;
    let best = s.library.search_grouped("needle", None);
    let best: [Vec<String>; 3] = [
        best.artists.items.into_iter().map(|a| a.id).collect(),
        best.albums.items.into_iter().map(|a| a.id).collect(),
        best.tracks.items.into_iter().map(|t| t.id).collect(),
    ];
    for (kind, best) in ["artist", "album", "song"].into_iter().zip(best) {
        let ids = s.pages("needle", kind, 25).await;
        assert_eq!((ids.len(), distinct(&ids)), (70, 70), "{kind}");
        // the interface keeps its 30 results, in the same order
        assert_eq!(best, ids[..30], "{kind}");
    }
}

#[tokio::test]
async fn folders_lead_to_every_song() {
    let s = Server::start(&four_albums()).await;
    let r = s.ok("getIndexes", &[]).await["indexes"].take();
    // date of the last track added, in milliseconds
    assert_eq!(r["lastModified"], 4_002_000);
    assert_eq!(r["ignoredArticles"], "");
    assert_eq!(strings(&r["index"], "name"), ["A", "B"]);

    let mut songs = Vec::new();
    for index in r["index"].as_array().unwrap() {
        for artist in index["artist"].as_array().unwrap() {
            let id = artist["id"].as_str().unwrap();
            let dir = s.ok("getMusicDirectory", &[("id", id)]).await["directory"].take();
            assert_eq!((&dir["id"], &dir["name"]), (&artist["id"], &artist["name"]));
            for album in dir["child"].as_array().unwrap() {
                assert_eq!(album["isDir"], true, "{album}");
                assert_eq!(album["parent"], id);
                let title = album["title"].clone();
                assert_eq!(title, album["album"]);
                let id = album["id"].as_str().unwrap();
                let dir = s.ok("getMusicDirectory", &[("id", id)]).await["directory"].take();
                assert_eq!((&dir["name"], &dir["parent"]), (&title, &artist["id"]));
                for song in dir["child"].as_array().unwrap() {
                    assert_eq!(song["isDir"], false);
                    assert_eq!(song["parent"], id);
                }
                songs.extend(strings(&dir["child"], "id"));
            }
        }
    }
    let want = [
        "Charlie1", "Charlie2", "Delta1", "Delta2", "Able1", "Able2", "Bravo1", "Bravo2",
    ];
    assert_eq!(songs, want);
    assert_eq!(s.error("getMusicDirectory", &[("id", "nope")]).await, 70);
    assert_eq!(s.error("getMusicDirectory", &[]).await, 10);
}

#[tokio::test]
async fn albums_are_folders_only_where_the_protocol_wants_them() {
    let s = Server::start(&four_albums()).await;
    let id = s.library.albums()[0].id.clone();
    s.ok("star", &[("albumId", &id)]).await;
    for (method, pointer, folder) in [
        ("search2", "/searchResult2/album/0", true),
        ("search3", "/searchResult3/album/0", false),
        ("getAlbumList", "/albumList/album/0", true),
        ("getAlbumList2", "/albumList2/album/0", false),
        ("getStarred", "/starred/album/0", true),
        ("getStarred2", "/starred2/album/0", false),
    ] {
        let r = s.ok(method, &[]).await;
        let album = r.pointer(pointer).unwrap_or(&Value::Null);
        assert!(album["name"].is_string(), "{method}: {r}");
        for key in ["isDir", "title", "parent", "album"] {
            assert_eq!(album.get(key).is_some(), folder, "{method} {key}");
        }
    }
    let r = s
        .ok("search2", &[("query", "bravo"), ("songOffset", "1")])
        .await;
    assert_eq!(strings(&r["searchResult2"]["song"], "id"), ["Bravo2"]);
}

#[tokio::test]
async fn album_lists_follow_their_type() {
    let s = Server::start(&four_albums()).await;
    let of = async |kind| s.albums(&[("type", kind)]).await;
    assert_eq!(of("newest").await, ["Delta", "Bravo", "Able", "Charlie"]);
    assert_eq!(of("alphabeticalByName").await[..2], ["Able", "Bravo"]);
    assert_eq!(of("alphabeticalByArtist").await[..2], ["Charlie", "Delta"]);
    let page = [("type", "newest"), ("size", "2"), ("offset", "1")];
    assert_eq!(s.albums(&page).await, ["Bravo", "Able"]);

    assert!(of("recent").await.is_empty() && of("frequent").await.is_empty());
    let plays = ["Bravo1", "Bravo2", "Able1", "Bravo1", "Charlie1"];
    for id in plays {
        s.ok("scrobble", &[("id", id)]).await;
    }
    assert_eq!(of("recent").await, ["Charlie", "Bravo", "Able"]);
    assert_eq!(of("frequent").await, ["Bravo", "Charlie", "Able"]);

    let years = async |from, to| {
        s.albums(&[("type", "byYear"), ("fromYear", from), ("toYear", to)])
            .await
    };
    assert_eq!(years("1990", "2005").await, ["Delta", "Charlie"]);
    assert_eq!(years("2010", "2000").await, ["Bravo", "Charlie"]);
    assert_eq!(years("0", "3000").await, ["Delta", "Charlie", "Bravo"]);
    for params in [&[("type", "byYear")][..], &[("type", "byGenre")]] {
        assert_eq!(s.error("getAlbumList2", params).await, 10, "{params:?}");
    }
    // one of the genres of the tag, as getGenres lists them
    let jazz = [("type", "byGenre"), ("genre", "jazz")];
    assert_eq!(s.albums(&jazz).await, ["Charlie"]);

    for album in s.library.albums() {
        s.ok("star", &[("albumId", &album.id)]).await;
    }
    let page = [("type", "starred"), ("size", "3"), ("offset", "3")];
    assert_eq!(s.albums(&page).await.len(), 1);
}

#[tokio::test]
async fn random_lists_change_and_songs_keep_to_the_years() {
    let mut tracks: Vec<Track> = (0..50)
        .map(|n| track(&n.to_string(), "Alpha", &format!("Album {n}")))
        .collect();
    for (t, year) in tracks.iter_mut().zip(1990..2030) {
        t.year = Some(year);
    }
    let s = Server::start(&tracks).await;
    let (one, two) = (
        s.albums(&[("type", "random")]).await,
        s.albums(&[("type", "random")]).await,
    );
    assert_ne!(one, two);
    assert_eq!((distinct(&one), distinct(&two)), (50, 50));

    for (params, want) in [
        (&[("fromYear", "2000"), ("toYear", "2004")][..], 5),
        (&[("fromYear", "2020")], 10),
        (&[("toYear", "1990")], 1),
        (&[("fromYear", "2000"), ("size", "3")], 3),
        // no filter: the songs without a year too
        (&[], 50),
    ] {
        let r = s.ok("getRandomSongs", params).await;
        let ids = strings(&r["randomSongs"]["song"], "id");
        assert_eq!((ids.len(), distinct(&ids)), (want, want), "{params:?}");
        for song in r["randomSongs"]["song"].as_array().unwrap() {
            let year = song["year"].as_u64();
            assert!(want == 50 || (1990..2030).contains(&year.unwrap()));
        }
    }
}

#[tokio::test]
async fn songs_albums_and_artists_send_what_auris_knows() {
    let mut full = track("full", "Alpha", "One");
    full.genre = Some("Rock; Jazz".into());
    full.format = Some(AudioFormat::Pcm {
        sample_rate: 96_000,
        bits: 24,
        channels: 2,
        codec: Some(Codec::Flac),
    });
    full.composer = Some("Carol".into());
    full.isrc = Some("FR1".into());
    full.label = Some("Label".into());
    full.mb_track_id = Some("mbid".into());
    full.has_cover = true;
    full.year = Some(1999);
    full.track_number = Some(3);
    let mut lossy = track("lossy", "Beta", "Two");
    lossy.artist = "Guest".into();
    lossy.format = Some(AudioFormat::Pcm {
        sample_rate: 44_100,
        bits: 16,
        channels: 2,
        codec: Some(Codec::Mp3),
    });
    let s = Server::start(&[full, lossy]).await;
    s.library.put_cover("full", b"picture").unwrap();
    let play = HistoryEntry {
        track_id: "full".into(),
        played_at: 1_600_000_000,
    };
    s.library.restore_history(&[play]).unwrap();
    let played = json!("2020-09-13T12:26:40Z");

    let song = s.ok("getSong", &[("id", "full")]).await["song"].take();
    let artist = json!([{ "id": song["artistId"], "name": "Alpha" }]);
    for (key, want) in [
        ("samplingRate", json!(96_000)),
        ("bitDepth", json!(24)),
        ("channelCount", json!(2)),
        ("genres", json!([{ "name": "Rock" }, { "name": "Jazz" }])),
        ("displayComposer", json!("Carol")),
        ("isrc", json!(["FR1"])),
        ("musicBrainzId", json!("mbid")),
        ("mediaType", json!("song")),
        ("displayArtist", json!("Alpha")),
        ("displayAlbumArtist", json!("Alpha")),
        ("artists", artist.clone()),
        ("albumArtists", artist.clone()),
        ("played", played.clone()),
        ("year", json!(1999)),
        ("track", json!(3)),
        ("coverArt", json!("full")),
    ] {
        assert_eq!(song[key], want, "{key}");
    }

    let song = s.ok("getSong", &[("id", "lossy")]).await["song"].take();
    // the decoder gives a depth to an MP3, which has none
    for key in [
        "year",
        "track",
        "discNumber",
        "size",
        "duration",
        "genre",
        "coverArt",
        "played",
        "bitDepth",
        "artistId",
    ] {
        assert!(song.get(key).is_none(), "{key}: {song}");
    }
    assert_eq!(song["displayArtist"], "Guest");
    assert_eq!(song["artists"], json!([]));
    assert_eq!(song["albumArtists"][0]["name"], "Beta");

    let albums = s.ok("getAlbumList2", &[]).await["albumList2"]["album"].take();
    for (key, want) in [
        ("genre", json!("Rock")),
        ("genres", json!([{ "name": "Rock" }, { "name": "Jazz" }])),
        ("artists", artist),
        ("displayArtist", json!("Alpha")),
        ("recordLabels", json!([{ "name": "Label" }])),
        ("played", played),
        ("coverArt", json!("full")),
    ] {
        assert_eq!(albums[0][key], want, "{key}");
    }
    for key in ["year", "genre", "played", "coverArt"] {
        assert!(albums[1].get(key).is_none(), "{key}: {albums}");
    }
    let r = s.ok("getArtists", &[]).await;
    let artist = |n| r["artists"]["index"][n]["artist"][0].clone();
    assert_eq!(artist(0)["coverArt"], "full");
    assert!(artist(1).get("coverArt").is_none());
}

#[tokio::test]
async fn a_playlist_says_when_it_changed() {
    let s = Server::start(&four_albums()).await;
    let p = s.library.create_playlist("Old", vec![]).unwrap();
    let smart = SmartRules {
        match_all: true,
        rules: vec![],
        sort: None,
        limit: None,
    };
    let smart = s.library.create_smart_playlist("Smart", smart).unwrap();
    // written an hour ago, by a version that kept no date of change
    let hour_ago = chrono::Utc::now().timestamp() - 3_600;
    let mut stored = json!([p, smart]);
    for p in stored.as_array_mut().unwrap() {
        p["created_at"] = json!(hour_ago);
        p.as_object_mut().unwrap().remove("changed_at");
    }
    let stored: Vec<auris_core::Playlist> = serde_json::from_value(stored).unwrap();
    s.library.restore_playlists(&stored).unwrap();

    let age = async |id: &str| {
        let r = s.ok("getPlaylist", &[("id", id)]).await["playlist"].take();
        let changed = r["changed"].as_str().unwrap_or_default().to_string();
        let changed = chrono::DateTime::parse_from_rfc3339(&changed).unwrap();
        chrono::Utc::now().timestamp() - changed.timestamp()
    };
    assert!(age(&p.id).await >= 3_600);
    // its content follows the library: never taken for unchanged
    assert!(age(&smart.id).await < 60);
    let added = [("playlistId", &*p.id), ("songIdToAdd", "Able1")];
    s.ok("updatePlaylist", &added).await;
    assert!(age(&p.id).await < 60);
    let r = s.ok("getPlaylists", &[]).await;
    assert!(r["playlists"]["playlist"][0]["changed"].is_string());
}
