//! Optional access token (#97): without a token everything is open; with a token,
//! the API requires a session cookie, a Bearer or ?access_token=, share links
//! stay public and the token is never returned in clear text.

use std::sync::Arc;

use auris_library::Library;
use auris_player::PlayerEngine;
use auris_sources::SourcesManager;
use auris_updater::{Updater, UpdaterConfig};
use auris_web::{AppState, router};

fn unique_tmp(tag: &str) -> std::path::PathBuf {
    use std::sync::atomic::{AtomicU64, Ordering};
    static SEQ: AtomicU64 = AtomicU64::new(0);
    let n = SEQ.fetch_add(1, Ordering::Relaxed);
    let nanos = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap()
        .as_nanos();
    std::env::temp_dir().join(format!("auris-{tag}-{}-{nanos}-{n}", std::process::id()))
}

async fn spawn_server(token: Option<&str>) -> (String, AppState) {
    let root = unique_tmp("webauth");
    std::fs::create_dir_all(root.join("music")).unwrap();
    let src = auris_core::Source::new_local("local1", root.join("music").to_str().unwrap());
    let sources = Arc::new(SourcesManager::new(vec![src]).unwrap());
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
    let state = AppState::new(engine, library, sources, updater, root.clone());
    if let Some(t) = token {
        state.settings.write().unwrap().system.access_token = Some(t.to_string());
    }
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    let st = state.clone();
    tokio::spawn(async move {
        axum::serve(listener, router(st)).await.unwrap();
    });
    (format!("http://{addr}"), state)
}

#[tokio::test]
async fn sans_token_tout_ouvert() {
    let (base, _state) = spawn_server(None).await;
    let http = reqwest::Client::new();
    let st: serde_json::Value = http
        .get(format!("{base}/api/auth/status"))
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    assert_eq!(st["required"], false);
    assert_eq!(st["authenticated"], true);
    let resp = http.get(format!("{base}/api/state")).send().await.unwrap();
    assert_eq!(resp.status(), 200);
}

#[tokio::test]
async fn avec_token_api_protegee_et_login() {
    let (base, _state) = spawn_server(Some("motdepasse-solide-1")).await;
    let http = reqwest::Client::new();

    // API locked without auth
    let resp = http.get(format!("{base}/api/state")).send().await.unwrap();
    assert_eq!(resp.status(), 401);

    // public status
    let st: serde_json::Value = http
        .get(format!("{base}/api/auth/status"))
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    assert_eq!(st["required"], true);
    assert_eq!(st["authenticated"], false);

    // wrong token -> 401
    let resp = http
        .post(format!("{base}/api/auth/login"))
        .json(&serde_json::json!({ "token": "faux" }))
        .send()
        .await
        .unwrap();
    assert_eq!(resp.status(), 401);

    // good token -> 200 + session cookie
    let resp = http
        .post(format!("{base}/api/auth/login"))
        .json(&serde_json::json!({ "token": "motdepasse-solide-1" }))
        .send()
        .await
        .unwrap();
    assert_eq!(resp.status(), 200);
    let cookie = resp
        .headers()
        .get("set-cookie")
        .unwrap()
        .to_str()
        .unwrap()
        .to_string();
    assert!(cookie.contains("auris_session="));

    // cookie -> API open
    let resp = http
        .get(format!("{base}/api/state"))
        .header("cookie", &cookie)
        .send()
        .await
        .unwrap();
    assert_eq!(resp.status(), 200);

    // Bearer -> API open
    let resp = http
        .get(format!("{base}/api/state"))
        .bearer_auth("motdepasse-solide-1")
        .send()
        .await
        .unwrap();
    assert_eq!(resp.status(), 200);

    // ?access_token= -> API open (browser websocket)
    let resp = http
        .get(format!("{base}/api/state?access_token=motdepasse-solide-1"))
        .send()
        .await
        .unwrap();
    assert_eq!(resp.status(), 200);

    // public share link: no 401
    let resp = http
        .get(format!("{base}/api/public/shares/inexistant"))
        .send()
        .await
        .unwrap();
    assert_ne!(resp.status(), 401);

    // the token is never returned in clear text by GET /api/settings
    let s: serde_json::Value = http
        .get(format!("{base}/api/settings"))
        .bearer_auth("motdepasse-solide-1")
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    assert_eq!(s["system"]["access_token"], "********");

    // PUT with "********" = unchanged; with "" = removal
    let mut body = s.clone();
    body["system"]["access_token"] = serde_json::json!("********");
    let resp = http
        .put(format!("{base}/api/settings"))
        .bearer_auth("motdepasse-solide-1")
        .json(&body)
        .send()
        .await
        .unwrap();
    assert_eq!(resp.status(), 200);
    let resp = http
        .get(format!("{base}/api/state"))
        .bearer_auth("motdepasse-solide-1")
        .send()
        .await
        .unwrap();
    assert_eq!(resp.status(), 200, "le token doit être conservé");

    let mut body = s.clone();
    body["system"]["access_token"] = serde_json::json!("");
    let resp = http
        .put(format!("{base}/api/settings"))
        .bearer_auth("motdepasse-solide-1")
        .json(&body)
        .send()
        .await
        .unwrap();
    assert_eq!(resp.status(), 200);
    // token removed -> no more protection
    let resp = http.get(format!("{base}/api/state")).send().await.unwrap();
    assert_eq!(resp.status(), 200);
}

#[tokio::test]
async fn logout_invalide_la_session() {
    let (base, _state) = spawn_server(Some("motdepasse-solide-2")).await;
    let http = reqwest::Client::new();
    let resp = http
        .post(format!("{base}/api/auth/login"))
        .json(&serde_json::json!({ "token": "motdepasse-solide-2" }))
        .send()
        .await
        .unwrap();
    let cookie = resp
        .headers()
        .get("set-cookie")
        .unwrap()
        .to_str()
        .unwrap()
        .split(';')
        .next()
        .unwrap()
        .to_string();
    let resp = http
        .get(format!("{base}/api/state"))
        .header("cookie", &cookie)
        .send()
        .await
        .unwrap();
    assert_eq!(resp.status(), 200);
    let resp = http
        .post(format!("{base}/api/auth/logout"))
        .header("cookie", &cookie)
        .send()
        .await
        .unwrap();
    assert_eq!(resp.status(), 200);
    let resp = http
        .get(format!("{base}/api/state"))
        .header("cookie", &cookie)
        .send()
        .await
        .unwrap();
    assert_eq!(resp.status(), 401);
}

// #589: a page on another site must not drive the API through the user's
// browser (CSRF / cross-site WebSocket), token configured or not.
#[tokio::test]
async fn origine_etrangere_refusee() {
    for token in [None, Some("motdepasse-solide-1")] {
        let (base, _state) = spawn_server(token).await;
        let http = reqwest::Client::new();
        let mut req = http
            .post(format!("{base}/api/player/pause"))
            .header("Origin", "https://evil.example");
        if let Some(t) = token {
            req = req.bearer_auth(t);
        }
        let resp = req.send().await.unwrap();
        assert_eq!(resp.status(), 403, "token {token:?}");
        assert!(resp.headers().get("access-control-allow-origin").is_none());
    }
}

#[tokio::test]
async fn meme_origine_ou_sans_origine_acceptee() {
    let (base, _state) = spawn_server(None).await;
    let http = reqwest::Client::new();
    let resp = http.get(format!("{base}/api/state")).send().await.unwrap();
    assert_eq!(resp.status(), 200);
    let resp = http
        .get(format!("{base}/api/state"))
        .header("Origin", &base)
        .send()
        .await
        .unwrap();
    assert_eq!(resp.status(), 200);
    // Behind a reverse proxy that rewrites Host, the public host is in X-Forwarded-Host.
    let resp = http
        .get(format!("{base}/api/state"))
        .header("Origin", "https://auris.example")
        .header("X-Forwarded-Host", "auris.example")
        .send()
        .await
        .unwrap();
    assert_eq!(resp.status(), 200);
}

#[tokio::test]
async fn player_queue_and_output_routes_need_the_token_621() {
    let (base, _state) = spawn_server(Some("motdepasse-solide-1")).await;
    let http = reqwest::Client::new();
    for route in [
        "GET /api/state",
        "POST /api/player/play",
        "POST /api/player/pause",
        "POST /api/player/resume",
        "POST /api/player/stop",
        "POST /api/player/next",
        "POST /api/player/prev",
        "POST /api/player/seek",
        "POST /api/player/volume",
        "POST /api/player/mute",
        "POST /api/player/repeat",
        "POST /api/player/shuffle",
        "POST /api/player/output",
        "GET /api/player/clients",
        "GET /api/queue",
        "POST /api/queue",
        "POST /api/queue/add",
        "POST /api/queue/add-next",
        "POST /api/queue/append",
        "POST /api/queue/move",
        "POST /api/queue/clear",
        "DELETE /api/queue/0",
        "GET /api/audio/devices",
        "GET /api/audio/input-devices",
        "POST /api/audio/device",
        "GET /api/audio/dop-status",
        "POST /api/audio/exclusive",
        "POST /api/audio/dop-setup",
        "POST /api/audio/restart-audio",
    ] {
        let (method, path) = route.split_once(' ').unwrap();
        let resp = http
            .request(method.parse().unwrap(), format!("{base}{path}"))
            .send()
            .await
            .unwrap();
        assert_eq!(resp.status(), 401, "{route}");
    }
}

#[tokio::test]
async fn library_playlist_and_private_share_routes_need_the_token_622() {
    let (base, _state) = spawn_server(Some("motdepasse-solide-1")).await;
    let http = reqwest::Client::new();
    for route in [
        "GET /api/library/tracks",
        "GET /api/library/tracks/page",
        "GET /api/library/tracks/x",
        "GET /api/library/facets",
        "GET /api/library/stats",
        "GET /api/library/loudness/x",
        "POST /api/library/loudness/scan",
        "GET /api/library/albums",
        "GET /api/library/albums/x",
        "GET /api/library/artists",
        "GET /api/library/artists/x",
        "GET /api/library/cover/x",
        "POST /api/library/scan",
        "GET /api/library/scan/status",
        "GET /api/library/search",
        "GET /api/library/history",
        "GET /api/listens/stats",
        "GET /api/favorites",
        "POST /api/favorites/toggle",
        "GET /api/favorites/resolved",
        "GET /api/pins",
        "POST /api/pins/toggle",
        "GET /api/pins/resolved",
        "GET /api/playlists",
        "POST /api/playlists",
        "GET /api/playlists/x",
        "PATCH /api/playlists/x",
        "DELETE /api/playlists/x",
        "POST /api/playlists/x/play",
        "POST /api/playlists/x/add",
        "GET /api/shares",
        "POST /api/shares",
        "DELETE /api/shares/x",
    ] {
        let (method, path) = route.split_once(' ').unwrap();
        let resp = http
            .request(method.parse().unwrap(), format!("{base}{path}"))
            .send()
            .await
            .unwrap();
        assert_eq!(resp.status(), 401, "{route}");
    }
}

#[tokio::test]
async fn a_public_share_answers_without_the_token_622() {
    let (base, state) = spawn_server(Some("motdepasse-solide-1")).await;
    std::fs::write(state.data_dir.join("music/song.wav"), b"sound").unwrap();
    let source = state.sources.list().remove(0).id;
    let track = auris_core::Track::new(format!("src://{source}/song.wav"), source);
    let lib = &state.library;
    lib.upsert_track(&track).unwrap();
    let list = lib
        .create_playlist("Mine", vec![track.id.clone()])
        .unwrap()
        .id;
    let share = |kind, id: &str| lib.create_share(kind, id, "Shared", None).unwrap().token;
    let one = share(auris_core::ShareKind::Track, &track.id);
    let many = share(auris_core::ShareKind::Playlist, &list);

    let http = reqwest::Client::new();
    for (path, body) in [
        (format!("/api/public/shares/{one}"), "song.wav"),
        (format!("/share/{one}"), "Shared"),
        (format!("/share/{one}/stream"), "sound"),
        (format!("/share/{many}/stream/{}", track.id), "sound"),
    ] {
        let resp = http.get(format!("{base}{path}")).send().await.unwrap();
        assert_eq!(resp.status(), 200, "{path}");
        assert!(resp.text().await.unwrap().contains(body), "{path}");
    }
}

#[tokio::test]
async fn the_last_routes_of_lib_rs_need_the_token_623() {
    let (base, _state) = spawn_server(Some("motdepasse-solide-1")).await;
    let http = reqwest::Client::new();
    for route in [
        "POST /api/plugins/install",
        "POST /api/plugins/x/install-from-catalog",
        "GET /api/plugins",
        "GET /api/plugins/catalog",
        "POST /api/plugins/x/enable",
        "POST /api/plugins/x/disable",
        "POST /api/plugins/x/call",
        "POST /api/plugins/x/test",
        "DELETE /api/plugins/x",
        "GET /api/fs/browse",
        "GET /api/browse",
        "GET /api/browse/tree",
        "GET /api/browse/cover",
        "DELETE /api/browse/file",
        "GET /api/sources",
        "POST /api/sources",
        "PUT /api/sources/x",
        "PATCH /api/sources/x",
        "DELETE /api/sources/x",
        "GET /api/sources/health",
        "POST /api/sources/x/probe",
        "POST /api/sources/x/test-playback",
        "POST /api/sources/x/move",
        "POST /api/sources/x/extract",
        "GET /api/sources/x/extract/status",
        "POST /api/sources/x/oauth/start",
        "GET /api/sources/x/oauth/status",
        "POST /api/sources/x/oauth/logout",
        "POST /api/sources/x/oauth/token",
        "GET /api/upnp/discover",
        "GET /api/usb/devices",
        "POST /api/transfer/copy",
        "GET /api/export",
        "GET /api/library/albums/x/export",
        "POST /api/lastfm/test",
        "POST /api/lastfm/token",
        "POST /api/lastfm/session",
        "POST /api/listenbrainz/test",
        "POST /api/discord/test",
        "GET /api/radios",
        "GET /api/podcasts",
        "GET /api/downloads",
        "GET /api/radio/record/status",
        "GET /api/ripcd/status",
        "GET /api/bluetooth/status",
        "GET /api/cast/devices",
        "GET /api/packs",
        "GET /api/themes/catalog",
        "GET /api/ytdlp/status",
        "GET /api/network/interfaces",
        "GET /api/flow",
        "POST /api/mix",
        "GET /api/infos/x",
        "GET /api/lyrics/x",
        "GET /api/library/artist_info/x",
        "GET /api/library/artist_image/x",
        "GET /socket.io/",
        "POST /socket.io/",
        "GET /ws",
        "GET /ws/audio",
    ] {
        let (method, path) = route.split_once(' ').unwrap();
        let resp = http
            .request(method.parse().unwrap(), format!("{base}{path}"))
            .send()
            .await
            .unwrap();
        assert_eq!(resp.status(), 401, "{route}");
    }
    // the page, the DLNA speaker and the Cast stream answer anyone
    for path in [
        "/",
        "/index.html",
        "/dlna/desc.xml",
        "/dlna/scpd/AVTransport.xml",
        "/cast/stream",
    ] {
        let resp = http.get(format!("{base}{path}")).send().await.unwrap();
        assert_eq!(resp.status(), 200, "{path}");
    }
}
