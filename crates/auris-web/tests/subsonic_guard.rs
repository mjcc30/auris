//! Subsonic requests sent together, and those of a page of another site
//! (#1086).

use std::collections::HashSet;
use std::path::PathBuf;
use std::sync::Arc;

use auris_core::Track;
use auris_library::Library;
use auris_player::PlayerEngine;
use auris_sources::SourcesManager;
use auris_updater::{Updater, UpdaterConfig};
use auris_web::{AppState, router};
use serde_json::{Value, json};

const SONGS: usize = 40;

struct Server {
    http: reqwest::Client,
    base: String,
    root: PathBuf,
    library: Arc<Library>,
    songs: Vec<String>,
}

impl Drop for Server {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.root);
    }
}

impl Server {
    /// `SONGS` songs in the index, without their files.
    async fn start(token: Option<&str>) -> Self {
        let root = std::env::temp_dir().join(format!("auris-subguard-{}", uuid::Uuid::new_v4()));
        let sources = Arc::new(SourcesManager::new(Vec::new()).unwrap());
        let library = Arc::new(Library::open(&root.join("db"), sources.clone()).unwrap());
        let songs = (0..SONGS).map(|n| {
            let t = Track::new(format!("src://s/{n}.mp3"), "s".into());
            library.upsert_track(&t).unwrap();
            t.id
        });
        let songs = songs.collect();
        let engine = PlayerEngine::start(sources.clone(), None, 80, false);
        let updater = Arc::new(Updater::new(UpdaterConfig {
            auto_check: false,
            ..Default::default()
        }));
        let state = AppState::new(engine, library.clone(), sources, updater, root.clone());
        state.settings.write().unwrap().system.access_token = token.map(str::to_string);
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let base = format!("http://{}", listener.local_addr().unwrap());
        tokio::spawn(async move {
            axum::serve(listener, router(state)).await.unwrap();
        });
        Self {
            http: reqwest::Client::new(),
            base,
            root,
            library,
            songs,
        }
    }

    /// Status and inner answer of `/rest/{query}` with these headers.
    async fn call(&self, query: &str, headers: &[(&'static str, &str)]) -> (u16, Value) {
        let mut request = self.http.get(format!("{}/rest/{query}&f=json", self.base));
        for (name, value) in headers {
            request = request.header(*name, *value);
        }
        let r = request.send().await.unwrap();
        let status = r.status().as_u16();
        let r: Value = r.json().await.unwrap();
        (status, r["subsonic-response"].clone())
    }

    /// `query` followed by the id of a song, once per song, all at once.
    async fn burst(&self, query: &str) {
        let calls = self.songs.iter().map(|id| async move {
            let (_, r) = self.call(&format!("{query}{id}"), &[]).await;
            assert_eq!(r["status"], "ok", "{r}");
        });
        futures_util::future::join_all(calls).await;
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 8)]
async fn stars_sent_together_are_all_kept() {
    let s = Server::start(None).await;
    for _ in 0..3 {
        s.burst("star?id=").await;
        let kept: HashSet<String> = s.library.favorites().tracks.into_iter().collect();
        assert_eq!(kept.len(), SONGS);
        s.burst("unstar?id=").await;
        assert_eq!(s.library.favorites().tracks, [""; 0]);
    }
    // the same song each time: it must not go back and forth
    let same = format!("star?id={}&x=", s.songs[0]);
    s.burst(&same).await;
    assert_eq!(s.library.favorites().tracks, [s.songs[0].clone()]);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 8)]
async fn songs_added_together_are_all_kept() {
    let s = Server::start(None).await;
    let id = s.library.create_playlist("Mix", vec![]).unwrap().id;
    s.burst(&format!("updatePlaylist?playlistId={id}&songIdToAdd="))
        .await;
    let kept = s.library.playlist(&id).unwrap().0.track_ids;
    assert_eq!(kept.iter().collect::<HashSet<_>>().len(), SONGS);
    // each one removes the first song of the list it finds
    s.burst(&format!(
        "updatePlaylist?playlistId={id}&songIndexToRemove=0&x="
    ))
    .await;
    assert_eq!(s.library.playlist(&id).unwrap().0.track_ids, [""; 0]);
}

/// The rule of the REST API (#589): without an access token, nothing else stops
/// a web page from using the browser of someone at home.
#[tokio::test]
async fn a_page_of_another_site_is_refused_without_an_access_token() {
    // the token of an emptied field is none
    for token in [None, Some(" ")] {
        let s = Server::start(token).await;
        let id = s.library.create_playlist("Mix", vec![]).unwrap().id;
        let delete = format!("deletePlaylist?id={id}");
        for headers in [
            &[("Origin", "https://evil.example")][..],
            &[("Origin", "null")],
            // a picture or a link of that page: a GET without `Origin`
            &[("Sec-Fetch-Site", "cross-site")],
            &[("Sec-Fetch-Site", "cross-site"), ("Origin", &s.base)],
        ] {
            for query in [&delete, "ping?", "getOpenSubsonicExtensions?"] {
                let (status, r) = s.call(query, headers).await;
                assert_eq!(status, 403, "{query} {headers:?}: {r}");
                let error = json!({ "code": 50, "message": "Origin not allowed" });
                assert_eq!(r["error"], error);
            }
        }
        assert_eq!(s.library.playlists().len(), 1);
    }
}

#[tokio::test]
async fn an_app_and_the_same_site_are_not_refused() {
    let s = Server::start(None).await;
    for headers in [
        &[][..],
        &[("Origin", s.base.as_str())],
        &[("Origin", &s.base), ("Sec-Fetch-Site", "same-origin")],
        // typed in the address bar
        &[("Sec-Fetch-Site", "none")],
        // behind a reverse proxy
        &[
            ("Origin", "https://auris.example"),
            ("X-Forwarded-Host", "auris.example"),
        ],
    ] {
        let (status, r) = s.call("ping?", headers).await;
        assert_eq!((status, &r["status"]), (200, &json!("ok")), "{headers:?}");
    }
}

/// A page does not know the token: with it, any site is welcome.
#[tokio::test]
async fn an_access_token_is_enough_from_anywhere() {
    let s = Server::start(Some("sesame")).await;
    let foreign = [
        ("Origin", "https://player.example"),
        ("Sec-Fetch-Site", "cross-site"),
    ];
    let (status, r) = s.call("ping?p=sesame", &foreign).await;
    assert_eq!((status, &r["status"]), (200, &json!("ok")));
    let (status, r) = s.call("ping?", &foreign).await;
    assert_eq!((status, &r["error"]["code"]), (200, &json!(40)));
}
