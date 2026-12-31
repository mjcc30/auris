//! The cover of a shared page (#1111): a visitor who is not signed in sees the
//! picture of what is shared, and of nothing else.

use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};

use auris_core::{ShareKind, Source, Track};
use auris_library::Library;
use auris_player::PlayerEngine;
use auris_sources::SourcesManager;
use auris_updater::{Updater, UpdaterConfig};
use auris_web::{AppState, router};

const TOKEN: &str = "motdepasse-solide-1";

fn unique_tmp(tag: &str) -> std::path::PathBuf {
    static SEQ: AtomicU64 = AtomicU64::new(0);
    let n = SEQ.fetch_add(1, Ordering::Relaxed);
    let nanos = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap()
        .as_nanos();
    std::env::temp_dir().join(format!("auris-{tag}-{}-{nanos}-{n}", std::process::id()))
}

/// Two albums of one track each, "one" and "two", with the picture `cover of <name>`.
struct Fixture {
    base: String,
    lib: Arc<Library>,
    one: Track,
    two: Track,
    /// Keeps its connections: one per request, left in TIME_WAIT by runs side
    /// by side, uses up the ports of Windows (#1121).
    http: reqwest::Client,
}

async fn spawn(token: Option<&str>) -> Fixture {
    let root = unique_tmp("sharecover");
    std::fs::create_dir_all(root.join("music")).unwrap();
    let mut src = Source::new_local("local1", root.join("music").to_str().unwrap());
    src.id = "local1".into(); // the URIs of the tracks name it
    let sources = Arc::new(SourcesManager::new(vec![src]).unwrap());
    // opened once: sled can hold its lock for a moment after a drop (#1121)
    let lib = Arc::new(Library::open(&root.join("db"), sources.clone()).unwrap());
    let track = |name: &str| {
        let mut t = Track::new(format!("src://local1/{name}.flac"), "local1".into());
        t.artist = "Artist".into();
        t.album_artist = "Artist".into();
        t.album = format!("Album {name}");
        t.title = format!("Track {name}");
        t.has_cover = true;
        t.finalize_keys();
        std::fs::write(root.join(format!("music/{name}.flac")), b"0123456789").unwrap();
        lib.upsert_track(&t).unwrap();
        lib.put_cover(&t.id, format!("cover of {name}").as_bytes())
            .unwrap();
        t
    };
    let (one, two) = (track("one"), track("two"));
    // a purge makes the albums match the tracks before it returns, and no track
    // is of this source
    assert_eq!(lib.purge_source("no-such-source").unwrap(), 0);
    assert_eq!(lib.albums().len(), 2);
    let engine = PlayerEngine::start(sources.clone(), None, 80, false);
    let updater = Arc::new(Updater::new(UpdaterConfig {
        repo_owner: "mjcc30".into(),
        repo_name: "auris".into(),
        bin_name: "auris".into(),
        current_version: "0.1.0".into(),
        auto_check: false,
        ..Default::default()
    }));
    let state = AppState::new(engine, lib.clone(), sources, updater, root);
    state.settings.write().unwrap().system.access_token = token.map(Into::into);
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    tokio::spawn(async move {
        axum::serve(listener, router(state)).await.unwrap();
    });
    Fixture {
        base: format!("http://{addr}"),
        lib,
        one,
        two,
        http: reqwest::Client::new(),
    }
}

impl Fixture {
    /// A link to track "one": alone, through its album, through a playlist.
    fn links(&self) -> [(ShareKind, String); 3] {
        let album = self
            .lib
            .albums()
            .into_iter()
            .find(|a| a.title == "Album one")
            .unwrap()
            .id;
        let list = self
            .lib
            .create_playlist("Mine", vec![self.one.id.clone()])
            .unwrap()
            .id;
        [
            (ShareKind::Track, self.one.id.clone()),
            (ShareKind::Album, album),
            (ShareKind::Playlist, list),
        ]
        .map(|(kind, id)| (kind, self.share(kind, &id, None)))
    }

    fn share(&self, kind: ShareKind, id: &str, expires: Option<i64>) -> String {
        self.lib
            .create_share(kind, id, "Shared", expires)
            .unwrap()
            .token
    }

    /// Answer of `path` to a visitor who is not signed in.
    async fn get(&self, path: &str) -> reqwest::Response {
        let url = format!("{}{path}", self.base);
        self.http.get(url).send().await.unwrap()
    }

    /// The picture at `path`, as text.
    async fn picture(&self, path: &str) -> String {
        let r = self.get(path).await;
        assert_eq!(r.status(), 200, "{path}");
        assert_eq!(r.headers()["content-type"], "image/jpeg", "{path}");
        // a copy kept by a browser or a proxy would outlive a revoked link
        assert_eq!(r.headers()["cache-control"], "no-store", "{path}");
        r.text().await.unwrap()
    }

    async fn refused(&self, path: &str) -> (u16, String) {
        let r = self.get(path).await;
        (r.status().as_u16(), r.text().await.unwrap())
    }
}

#[tokio::test]
async fn a_shared_page_shows_its_cover_with_or_without_an_access_token() {
    for access in [Some(TOKEN), None] {
        let f = spawn(access).await;
        for (kind, token) in f.links() {
            let data: serde_json::Value = f
                .get(&format!("/api/public/shares/{token}"))
                .await
                .json()
                .await
                .unwrap();
            let url = data["cover_url"].as_str().unwrap();
            assert_eq!(data["tracks"][0]["cover_url"], url, "{kind:?}");
            let page = f.get(&format!("/share/{token}")).await;
            let page = page.text().await.unwrap();
            assert!(page.contains(&format!("src=\"{url}\"")), "{kind:?}");

            assert_eq!(f.picture(url).await, "cover of one", "{kind:?}");
        }
    }
}

#[tokio::test]
async fn a_link_opens_no_other_cover() {
    let f = spawn(Some(TOKEN)).await;
    for (kind, token) in f.links() {
        for id in [&f.two.id, "unknown", "..%2F..%2Fconfig.toml"] {
            let got = f.refused(&format!("/share/{token}/cover/{id}")).await;
            let stream = f.refused(&format!("/share/{token}/stream/{id}")).await;
            assert_eq!(got.0, 404, "{kind:?} {id}");
            assert_eq!(got, stream, "{kind:?} {id}: same answer as the stream");
        }
    }
    for id in [&f.one.id, &f.two.id] {
        let r = f.get(&format!("/api/library/cover/{id}")).await;
        assert_eq!(r.status(), 401, "the library stays closed");
    }
}

#[tokio::test]
async fn a_link_that_ended_opens_no_cover() {
    let f = spawn(Some(TOKEN)).await;
    let id = &f.one.id;
    let revoked = f.share(ShareKind::Track, id, None);
    let cover = format!("/share/{revoked}/cover/{id}");
    assert_eq!(f.picture(&cover).await, "cover of one");
    assert!(f.lib.delete_share(&revoked).unwrap());

    let expired = f.share(ShareKind::Track, id, Some(-1));
    for token in [revoked.as_str(), expired.as_str(), "0000"] {
        let got = f.refused(&format!("/share/{token}/cover/{id}")).await;
        let stream = f.refused(&format!("/share/{token}/stream/{id}")).await;
        assert_eq!(got.0, 404, "{token}");
        assert_eq!(got, stream, "{token}: same answer as the stream");
    }
}

#[tokio::test]
async fn a_track_taken_out_of_a_shared_playlist_loses_its_cover() {
    let f = spawn(Some(TOKEN)).await;
    let ids = vec![f.one.id.clone(), f.two.id.clone()];
    let list = f.lib.create_playlist("Mine", ids).unwrap().id;
    let token = f.share(ShareKind::Playlist, &list, None);
    let cover = format!("/share/{token}/cover/{}", f.two.id);
    assert_eq!(f.picture(&cover).await, "cover of two");
    f.lib
        .update_playlist(&list, None, None, Some(vec![f.one.id.clone()]))
        .unwrap();
    assert_eq!(f.get(&cover).await.status(), 404);
}

/// The streams of a link take a `Range` (#1066), which opens no more than the
/// link does.
#[tokio::test]
async fn a_range_of_a_shared_stream_opens_no_more_than_the_link() {
    let f = spawn(Some(TOKEN)).await;
    let id = &f.one.id;
    let range = async |path: &str, range: &str, funnel: bool| {
        let mut r = f
            .http
            .get(format!("{}{path}", f.base))
            .header("range", range);
        if funnel {
            r = r.header("Tailscale-Funnel-Request", "?1");
        }
        r.send().await.unwrap()
    };
    for (kind, token) in f.links() {
        let url = match kind {
            ShareKind::Track => format!("/share/{token}/stream"),
            _ => format!("/share/{token}/stream/{id}"),
        };
        let r = range(&url, "bytes=-1", false).await;
        assert_eq!(r.status(), 206, "{kind:?}");
        assert_eq!(r.headers()["content-range"], "bytes 9-9/10", "{kind:?}");
        assert_eq!(r.text().await.unwrap(), "9", "{kind:?}");
        let r = range(&url, "bytes=10-", false).await;
        assert_eq!(r.status(), 416, "{kind:?}");
        assert_eq!(r.headers()["content-range"], "bytes */10", "{kind:?}");

        let other = format!("/share/{token}/stream/{}", f.two.id);
        assert_eq!(range(&other, "bytes=0-", false).await.status(), 404);
        assert_eq!(range(&url, "bytes=0-", true).await.status(), 404);
    }
    let revoked = f.share(ShareKind::Track, id, None);
    assert!(f.lib.delete_share(&revoked).unwrap());
    let expired = f.share(ShareKind::Track, id, Some(-1));
    for token in [revoked.as_str(), expired.as_str(), "0000"] {
        for url in ["/stream".to_string(), format!("/stream/{id}")] {
            let r = range(&format!("/share/{token}{url}"), "bytes=0-", false).await;
            assert_eq!(r.status(), 404, "{token} {url}");
        }
    }
}

#[tokio::test]
async fn the_public_internet_reaches_no_shared_cover() {
    let f = spawn(Some(TOKEN)).await;
    let token = f.share(ShareKind::Track, &f.one.id, None);
    for path in ["", "/stream", &format!("/cover/{}", f.one.id)] {
        let r = f
            .http
            .get(format!("{}/share/{token}{path}", f.base))
            .header("Tailscale-Funnel-Request", "?1")
            .send()
            .await
            .unwrap();
        assert_eq!(r.status(), 404, "{path}");
        assert_eq!(r.text().await.unwrap(), "", "{path}: bare 404");
    }
}
