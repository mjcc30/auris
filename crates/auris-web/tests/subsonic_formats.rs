//! Integration tests of the Subsonic answer formats (XML by default, JSON,
//! JSONP), of the OpenSubsonic envelope and of the error messages (#1086).

use std::sync::Arc;

use auris_core::{Source, Track};
use auris_library::Library;
use auris_player::PlayerEngine;
use auris_sources::SourcesManager;
use auris_updater::{Updater, UpdaterConfig};
use auris_web::{AppState, router};
use serde_json::{Value, json};

const VERSION: &str = env!("CARGO_PKG_VERSION");
const XML: &str = "application/xml; charset=utf-8";
const JSON: &str = "application/json";
const JSONP: &str = "application/javascript; charset=utf-8";

struct Server {
    http: reqwest::Client,
    base: String,
    /// Track with hostile tags, whose file does not exist.
    track: String,
}

struct Answer {
    status: u16,
    content_type: String,
    body: String,
}

impl Server {
    async fn start(token: Option<&str>) -> Self {
        let root = std::env::temp_dir().join(format!("auris-subfmt-{}", uuid::Uuid::new_v4()));
        let music = root.join("music");
        std::fs::create_dir_all(&music).unwrap();
        let mut src = Source::new_local("local1", music.to_str().unwrap());
        src.id = "local1".into();
        let sources = Arc::new(SourcesManager::new(vec![src]).unwrap());
        let library = Arc::new(Library::open(&root.join("db"), sources.clone()).unwrap());
        let mut t = Track::new("src://local1/gone.wav".into(), "local1".into());
        t.title = "a\u{1}b \"<é>\" & 'c'\nd\u{fffe}".into();
        t.genre = Some("R&B\u{b} <3".into());
        library.upsert_track(&t).unwrap();
        let engine = PlayerEngine::start(sources.clone(), None, 80, false);
        let updater = Arc::new(Updater::new(UpdaterConfig {
            auto_check: false,
            ..Default::default()
        }));
        let state = AppState::new(engine, library, sources, updater, root);
        state.settings.write().unwrap().system.access_token = token.map(str::to_string);
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let base = format!("http://{}", listener.local_addr().unwrap());
        tokio::spawn(async move {
            axum::serve(listener, router(state)).await.unwrap();
        });
        Self {
            http: reqwest::Client::new(),
            base,
            track: t.id,
        }
    }

    async fn get(&self, method: &str, params: &[(&str, &str)]) -> Answer {
        let url = format!("{}/rest/{method}.view", self.base);
        read(self.http.get(url).query(params)).await
    }

    /// Inner object of a JSON answer.
    async fn json(&self, method: &str, params: &[(&str, &str)]) -> Value {
        let a = self.get(method, &[params, &[("f", "json")]].concat()).await;
        assert_eq!(a.content_type, JSON);
        let v: Value = serde_json::from_str(&a.body).unwrap();
        v["subsonic-response"].clone()
    }
}

async fn read(request: reqwest::RequestBuilder) -> Answer {
    let r = request.send().await.unwrap();
    Answer {
        status: r.status().as_u16(),
        content_type: r.headers()["content-type"].to_str().unwrap().into(),
        body: r.text().await.unwrap(),
    }
}

/// The whole XML document of a `status` answer around `content`.
fn document(status: &str, content: &str) -> String {
    format!(
        "<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n<subsonic-response openSubsonic=\"true\" \
         serverVersion=\"{VERSION}\" status=\"{status}\" type=\"auris\" version=\"1.16.1\" \
         xmlns=\"http://subsonic.org/restapi\">{content}</subsonic-response>"
    )
}

#[tokio::test]
async fn xml_is_the_default_format() {
    let s = Server::start(None).await;
    for params in [&[][..], &[("f", "xml")], &[("f", "")]] {
        let a = s.get("ping", params).await;
        assert_eq!((a.status, a.content_type.as_str()), (200, XML));
        assert_eq!(a.body, document("ok", ""), "{params:?}");
    }
    let a = s.get("getMusicFolders", &[]).await;
    let folder = "<musicFolders><musicFolder id=\"0\" name=\"Bibliothèque\"></musicFolder>";
    assert_eq!(a.body, document("ok", &format!("{folder}</musicFolders>")));
}

#[tokio::test]
async fn hostile_tags_stay_valid_xml() {
    let s = Server::start(None).await;
    let song = s.get("getSong", &[("id", &s.track)]).await.body;
    let title = " title=\"ab &quot;&lt;é&gt;&quot; &amp; 'c'&#10;d\"";
    assert!(song.contains(title), "{song}");
    // null in JSON: left out
    assert!(!song.contains("coverArt"), "{song}");
    // the name of a genre is the text of its element
    let genres = s.get("getGenres", &[]).await.body;
    assert!(genres.contains(">R&amp;B &lt;3</genre>"), "{genres}");

    // JSON keeps the tags as they are
    let song = s.json("getSong", &[("id", &s.track)]).await["song"].clone();
    assert_eq!(song["title"], "a\u{1}b \"<é>\" & 'c'\nd\u{fffe}");
    assert!(song["coverArt"].is_null());
}

#[tokio::test]
async fn the_envelope_names_the_server() {
    let s = Server::start(None).await;
    let common = json!({
        "status": "ok",
        "version": "1.16.1",
        "type": "auris",
        "serverVersion": VERSION,
        "openSubsonic": true,
    });
    assert_eq!(s.json("ping", &[]).await, common);
    let mut failed = common;
    failed["status"] = json!("failed");
    failed["error"] = json!({ "code": 10, "message": "Required parameter is missing: id" });
    assert_eq!(s.json("getSong", &[]).await, failed);
}

#[tokio::test]
async fn jsonp_calls_the_callback() {
    let s = Server::start(Some("sesame")).await;
    let login = ("p", "sesame");
    let json = s.get("ping", &[login, ("f", "json")]).await.body;
    for callback in ["cb", "jQuery123_456", "_x", "$"] {
        let a = s
            .get("ping", &[login, ("f", "jsonp"), ("callback", callback)])
            .await;
        assert_eq!((a.status, a.content_type.as_str()), (200, JSONP));
        assert_eq!(a.body, format!("{callback}({json});"));
    }
}

/// Any web page can load a script from the server: without a token to present,
/// it would read the library (#589).
#[tokio::test]
async fn jsonp_is_refused_without_an_access_token() {
    for token in [None, Some(" ")] {
        let s = Server::start(token).await;
        let jsonp = [("f", "jsonp"), ("callback", "cb")];
        for (method, params) in [
            ("search3", &[("query", "")][..]),
            ("getPlaylists", &[]),
            ("createPlaylist", &[("name", "a")]),
            ("stream", &[("id", s.track.as_str())]),
        ] {
            let a = s.get(method, &[params, &jsonp].concat()).await;
            assert_eq!((a.status, a.content_type.as_str()), (200, JSON));
            assert!(!a.body.contains("cb"), "{method}: {}", a.body);
            let v: Value = serde_json::from_str(&a.body).unwrap();
            let error = json!({
                "code": 0,
                "message": "JSONP needs an access token on this server",
            });
            assert_eq!(v["subsonic-response"]["error"], error, "{method}");
        }
        // refused before the call, not after
        let playlists = s.json("getPlaylists", &[]).await["playlists"].clone();
        assert_eq!(playlists["playlist"], json!([]));
    }
}

#[tokio::test]
async fn an_unsafe_callback_is_never_written() {
    let s = Server::start(None).await;
    for (callback, code) in [
        ("", 10),
        ("alert(1)//", 0),
        ("a b", 0),
        ("a.b", 0),
        ("1a", 0),
        ("é", 0),
        ("</script>", 0),
    ] {
        let a = s
            .get("ping", &[("f", "jsonp"), ("callback", callback)])
            .await;
        assert_eq!(a.content_type, JSON, "{callback}");
        let v: Value = serde_json::from_str(&a.body).unwrap();
        assert_eq!(v["subsonic-response"]["error"]["code"], code, "{callback}");
        assert!(callback.is_empty() || !a.body.contains(callback));
    }
}

#[tokio::test]
async fn an_unknown_format_is_refused_in_xml() {
    let s = Server::start(None).await;
    let a = s.get("ping", &[("f", "yaml")]).await;
    let error = "<error code=\"0\" message=\"Unknown format: yaml\"></error>";
    assert_eq!(a.content_type, XML);
    assert_eq!(a.body, document("failed", error));
}

#[tokio::test]
async fn extensions_are_public_and_nothing_else_is() {
    let s = Server::start(Some("sesame")).await;
    // a stream only starts in the middle with ffmpeg, which CI does not have
    let converts = auris_player::ffmpeg::ffmpeg_disponible();
    let mut names = vec!["formPost", "songLyrics"];
    if converts {
        names.insert(1, "transcodeOffset");
    }
    let extension = |name: &&str| json!({ "name": name, "versions": [1] });
    let extensions: Vec<Value> = names.iter().map(extension).collect();
    let r = s.json("getOpenSubsonicExtensions", &[]).await;
    assert_eq!(r["openSubsonicExtensions"], json!(extensions));
    let a = s.get("getOpenSubsonicExtensions", &[]).await;
    let element = |name: &&str| {
        format!(
            "<openSubsonicExtensions name=\"{name}\"><versions>1</versions>\
             </openSubsonicExtensions>"
        )
    };
    let xml: String = names.iter().map(element).collect();
    assert_eq!(a.body, document("ok", &xml));
    for method in ["ping", "getUser", "getMusicFolders", "stream", "nope"] {
        let a = s.get(method, &[("p", "wrong"), ("u", "me")]).await;
        let error = "<error code=\"40\" message=\"Wrong username or password\"></error>";
        assert_eq!(a.body, document("failed", error), "{method}");
    }
}

#[tokio::test]
async fn a_form_post_chooses_its_format() {
    let s = Server::start(Some("sesame")).await;
    let request = s
        .http
        .post(format!("{}/rest/ping", s.base))
        .header("content-type", "application/x-www-form-urlencoded")
        .body("u=me&p=sesame&f=jsonp&callback=cb");
    let a = read(request).await;
    assert_eq!(a.content_type, JSONP);
    assert!(a.body.contains("\"status\":\"ok\""), "{}", a.body);
}

#[tokio::test]
async fn a_user_can_do_what_the_api_offers() {
    let s = Server::start(None).await;
    let user = s.json("getUser", &[("u", "me"), ("username", "Zoé")]).await;
    assert_eq!(
        user["user"],
        json!({
            "username": "Zoé",
            "folder": [0],
            "scrobblingEnabled": true,
            "downloadRole": true,
            "playlistRole": true,
            "coverArtRole": false,
            "streamRole": true,
            "adminRole": true,
            "settingsRole": false,
            "uploadRole": false,
            "commentRole": true,
            "podcastRole": false,
            "jukeboxRole": false,
            "shareRole": false,
            "videoConversionRole": false,
        })
    );
    let xml = s.get("getUser", &[("username", "a")]).await.body;
    assert!(xml.contains(" username=\"a\""), "{xml}");
    assert!(xml.contains("><folder>0</folder></user>"), "{xml}");
    // no `username`: the caller
    let user = s.json("getUser", &[("u", "me")]).await;
    assert_eq!(user["user"]["username"], "me");
    assert_eq!(s.json("getUser", &[]).await["error"]["code"], 10);
}

#[tokio::test]
async fn binary_methods_fail_in_the_requested_format() {
    let s = Server::start(Some("sesame")).await;
    let login = ("p", "sesame");
    for (method, id, status, code, message) in [
        ("stream", "nope", 200, 70, "Song not found"),
        ("download", "nope", 200, 70, "Song not found"),
        ("stream", s.track.as_str(), 200, 70, "Cannot open the song"),
        ("getCoverArt", "nope", 404, 70, "Cover art not found"),
        ("stream", "", 200, 10, "Required parameter is missing: id"),
        (
            "getCoverArt",
            "",
            200,
            10,
            "Required parameter is missing: id",
        ),
    ] {
        let error = format!("<error code=\"{code}\" message=\"{message}\"></error>");
        let a = s.get(method, &[login, ("id", id)]).await;
        assert_eq!((a.status, a.content_type.as_str()), (status, XML));
        assert_eq!(a.body, document("failed", &error), "{method} {id}");

        let a = s.get(method, &[login, ("id", id), ("f", "json")]).await;
        assert_eq!((a.status, a.content_type.as_str()), (status, JSON));
        let v: Value = serde_json::from_str(&a.body).unwrap();
        let error = json!({ "code": code, "message": message });
        assert_eq!(v["subsonic-response"]["error"], error, "{method} {id}");

        let a = s
            .get(
                method,
                &[login, ("id", id), ("f", "jsonp"), ("callback", "cb")],
            )
            .await;
        assert_eq!((a.status, a.content_type.as_str()), (status, JSONP));
        assert!(a.body.starts_with("cb({"), "{}", a.body);
    }
}

#[tokio::test]
async fn errors_are_in_english() {
    let s = Server::start(None).await;
    for (method, params, code, message) in [
        ("nope", &[][..], 0, "Unknown method: nope"),
        ("getArtist", &[("id", "x")], 70, "Artist not found"),
        ("getAlbum", &[("id", "x")], 70, "Album not found"),
        ("getSong", &[("id", "x")], 70, "Song not found"),
        ("scrobble", &[("id", "x")], 70, "Song not found"),
        ("star", &[("id", "x")], 70, "Not found: x"),
        (
            "star",
            &[],
            10,
            "Required parameter is missing: id, albumId or artistId",
        ),
        ("getPlaylist", &[("id", "x")], 70, "Playlist not found"),
        (
            "createPlaylist",
            &[],
            10,
            "Required parameter is missing: name or playlistId",
        ),
        (
            "createPlaylist",
            &[("name", "a"), ("songId", "x")],
            70,
            "Song not found: x",
        ),
        (
            "updatePlaylist",
            &[],
            10,
            "Required parameter is missing: playlistId",
        ),
    ] {
        let r = s.json(method, params).await;
        let error = json!({ "code": code, "message": message });
        assert_eq!(r["error"], error, "{method} {params:?}");
    }
}
