//! Integration tests: config backup / restore (#40) —
//! `GET /api/settings/backup` (ZIP), `POST /api/settings/restore` (roundtrip),
//! WebDAV variants (PUT/GET) against a fake mini-server.

use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};

use auris_core::{FavKind, PinKind, ShareKind, Source, Track, ZipWriter, read_zip};
use auris_library::Library;
use auris_player::PlayerEngine;
use auris_sources::SourcesManager;
use auris_updater::{Updater, UpdaterConfig};
use auris_web::{AppState, router};

fn unique_tmp(tag: &str) -> std::path::PathBuf {
    static SEQ: AtomicU64 = AtomicU64::new(0);
    let n = SEQ.fetch_add(1, Ordering::Relaxed);
    let nanos = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap()
        .as_nanos();
    std::env::temp_dir().join(format!("auris-{tag}-{}-{nanos}-{n}", std::process::id()))
}

fn make_track(uri: &str, artist: &str, album: &str, title: &str) -> Track {
    let mut t = Track::new(format!("src://local1/{uri}"), "local1".into());
    t.artist = artist.into();
    t.album_artist = artist.into();
    t.album = album.into();
    t.title = title.into();
    t.duration_secs = Some(60.0);
    t.finalize_keys();
    t
}

async fn spawn_server(tag: &str) -> (String, std::path::PathBuf, Arc<Library>) {
    let root = unique_tmp(tag);
    let music = root.join("music");
    std::fs::create_dir_all(&music).unwrap();
    std::fs::write(root.join("config.toml"), "port = 3000\nvolume = 42\n").unwrap();
    let src = Source::new_local("local1", music.to_str().unwrap());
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
    let state = AppState::new(engine, library.clone(), sources, updater, root.clone());

    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    tokio::spawn(async move {
        axum::serve(listener, router(state)).await.unwrap();
    });
    (format!("http://{addr}"), root, library)
}

/// Fake WebDAV mini-server: PUT then GET return the stored bytes.
async fn spawn_fake_webdav() -> (String, Arc<Mutex<Vec<u8>>>) {
    use axum::{Router, body::Bytes, extract::Path};
    let store: Arc<Mutex<Vec<u8>>> = Arc::new(Mutex::new(Vec::new()));
    let st = store.clone();
    let st_get = store.clone();
    let app = Router::new().route(
        "/dav/{name}",
        axum::routing::put(move |Path(name): Path<String>, body: Bytes| {
            let st = st.clone();
            async move {
                assert!(name.ends_with(".zip"));
                *st.lock().unwrap() = body.to_vec();
                axum::http::StatusCode::CREATED
            }
        })
        .get(move |Path(name): Path<String>| {
            let st = st_get.clone();
            async move {
                assert!(name.ends_with(".zip"));
                axum::response::Response::builder()
                    .status(200)
                    .body(axum::body::Body::from(st.lock().unwrap().clone()))
                    .unwrap()
            }
        }),
    );
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    tokio::spawn(async move {
        axum::serve(listener, app).await.unwrap();
    });
    (format!("http://{addr}"), store)
}

#[tokio::test]
async fn backup_restore_roundtrip_zip_local() {
    let (base_a, root_a, lib_a) = spawn_server("bak-a").await;
    let t = make_track("a/1.flac", "Radiohead", "OK Computer", "Airbag");
    lib_a.upsert_track(&t).unwrap();
    let tid = t.id.clone();
    lib_a.toggle_favorite(FavKind::Track, &tid).unwrap();
    lib_a.toggle_pin(PinKind::Album, "album-key-1").unwrap();
    let pl = lib_a
        .create_playlist("Ma liste", vec![tid.clone()])
        .unwrap();
    lib_a.record_play(&tid).unwrap();
    lib_a.set_rating(&tid, 4).unwrap();
    lib_a.set_bookmark(&tid, 1_000, "here").unwrap();
    let share = lib_a
        .create_share(ShareKind::Track, &tid, "Airbag", None)
        .unwrap();
    let http = reqwest::Client::new();

    // --- backup: downloadable ZIP ---
    let resp = http
        .get(format!("{base_a}/api/settings/backup"))
        .send()
        .await
        .unwrap();
    assert_eq!(resp.status(), 200);
    let ct = resp
        .headers()
        .get("content-type")
        .unwrap()
        .to_str()
        .unwrap()
        .to_string();
    assert!(ct.contains("application/zip"), "content-type: {ct}");
    let bytes = resp.bytes().await.unwrap().to_vec();

    // the ZIP contains manifest + config + all data
    let entries = read_zip(&bytes).unwrap();
    let names: Vec<&str> = entries.iter().map(|(n, _)| n.as_str()).collect();
    for attendu in [
        "manifest.json",
        "config.toml",
        "data/favorites.json",
        "data/pins.json",
        "data/playlists.json",
        "data/history.json",
        "data/shares.json",
        "data/app_queue.json",
        "data/ratings.json",
        "data/bookmarks.json",
        "data/skips.json",
        "data/match_choices.json",
        "data/records.json.gz",
        "data/settings.json",
    ] {
        assert!(
            names.contains(&attendu),
            "entree manquante: {attendu} dans {names:?}"
        );
    }
    let cfg = entries
        .iter()
        .find(|(n, _)| n == "config.toml")
        .unwrap()
        .1
        .clone();
    assert!(String::from_utf8_lossy(&cfg).contains("volume = 42"));

    // --- restore on a second instance (empty data-dir, track re-scanned) ---
    let (base_b, root_b, lib_b) = spawn_server("bak-b").await;
    lib_b.upsert_track(&t).unwrap(); // lib_b.upsert_track(&t).unwrap(); // the library is re-scanned, not in the ZIP
    let r: serde_json::Value = http
        .post(format!("{base_b}/api/settings/restore"))
        .header("content-type", "application/zip")
        .body(bytes.clone())
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    assert_eq!(r["files"].as_u64().unwrap(), 14);
    assert!(!root_b.join("restore-pending.zip").exists());
    assert_eq!(lib_b.ratings(), lib_a.ratings());
    assert_eq!(lib_b.bookmarks(), lib_a.bookmarks());
    assert_eq!(r["restored"]["favorites"], true);
    assert_eq!(r["restored"]["playlists"], 1);
    assert_eq!(r["restored"]["history"], 1);
    assert_eq!(r["restored"]["shares"], 1);
    assert_eq!(r["config_restored"], true);

    // config.toml written (and old .bak backup created)
    let cfg_b = std::fs::read_to_string(root_b.join("config.toml")).unwrap();
    assert!(cfg_b.contains("volume = 42"));
    assert!(root_b.join("config.toml.bak").exists());

    // data verifiable via the existing APIs
    let favs: serde_json::Value = http
        .get(format!("{base_b}/api/favorites"))
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    assert_eq!(favs["tracks"][0], tid);
    let pins: serde_json::Value = http
        .get(format!("{base_b}/api/pins"))
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    assert_eq!(pins["albums"][0], "album-key-1");
    let pls: serde_json::Value = http
        .get(format!("{base_b}/api/playlists"))
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    let pls = pls.as_array().unwrap();
    assert_eq!(pls.len(), 1);
    assert_eq!(pls[0]["id"], pl.id);
    assert_eq!(pls[0]["track_ids"][0], tid);
    let hist: serde_json::Value = http
        .get(format!("{base_b}/api/library/history?limit=10"))
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    let hist = hist.as_array().unwrap();
    assert_eq!(hist.len(), 1);
    assert_eq!(hist[0]["id"], tid);
    let shares: serde_json::Value = http
        .get(format!("{base_b}/api/shares"))
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    let shares = shares.as_array().unwrap();
    assert_eq!(shares.len(), 1);
    assert_eq!(shares[0]["token"], share.token);

    // restore with an invalid body -> 400
    let resp = http
        .post(format!("{base_b}/api/settings/restore"))
        .header("content-type", "application/zip")
        .body(b"ceci n'est pas un zip".to_vec())
        .send()
        .await
        .unwrap();
    assert_eq!(resp.status(), 400);

    let _ = std::fs::remove_dir_all(&root_a);
    let _ = std::fs::remove_dir_all(&root_b);
}

#[tokio::test]
async fn backup_restore_via_webdav() {
    let (base_a, _root_a, lib_a) = spawn_server("dav-a").await;
    let t = make_track("a/1.flac", "Björk", "Homogenic", "Hunter");
    lib_a.upsert_track(&t).unwrap();
    lib_a.toggle_favorite(FavKind::Track, &t.id).unwrap();

    let (dav_base, store) = spawn_fake_webdav().await;
    let http = reqwest::Client::new();

    // WebDAV push
    let r: serde_json::Value = http
        .post(format!("{base_a}/api/settings/backup/webdav"))
        .json(&serde_json::json!({
            "url": format!("{dav_base}/dav"),
            "name": "test-backup.zip",
        }))
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    assert!(
        r["pushed"]
            .as_str()
            .unwrap()
            .ends_with("/dav/test-backup.zip")
    );
    assert!(r["bytes"].as_u64().unwrap() > 100);
    assert!(!store.lock().unwrap().is_empty());

    // restore from WebDAV on another instance
    let (base_b, _root_b, _lib_b) = spawn_server("dav-b").await;
    let r: serde_json::Value = http
        .post(format!("{base_b}/api/settings/restore/webdav"))
        .json(&serde_json::json!({
            "url": format!("{dav_base}/dav/test-backup.zip"),
        }))
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    assert_eq!(r["restored"]["favorites"], true);
    let favs: serde_json::Value = http
        .get(format!("{base_b}/api/favorites"))
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    assert_eq!(favs["tracks"][0], t.id);

    // empty URL -> 400
    let resp = http
        .post(format!("{base_b}/api/settings/backup/webdav"))
        .json(&serde_json::json!({ "url": "  " }))
        .send()
        .await
        .unwrap();
    assert_eq!(resp.status(), 400);
}

#[tokio::test]
async fn restore_rejects_empty_or_invalid_utf8_config_and_preserves_existing_702() {
    let (base, root, lib) = spawn_server("bak-invalid").await;
    let http = reqwest::Client::new();
    let original = std::fs::read(root.join("config.toml")).unwrap();

    for bad_cfg in [
        b"".as_slice(),
        b"   \n  ".as_slice(),
        b"\xff\xfe".as_slice(),
    ] {
        let mut z = ZipWriter::new();
        z.add_file(
            "data/favorites.json",
            br#"{"tracks":["should-not-be-restored"],"albums":[],"artists":[],"radios":[]}"#,
        );
        z.add_file("config.toml", bad_cfg);
        let resp = http
            .post(format!("{base}/api/settings/restore"))
            .header("content-type", "application/zip")
            .body(z.finish())
            .send()
            .await
            .unwrap();
        assert_eq!(resp.status(), 400, "bad config {bad_cfg:?} must return 400");
        assert_eq!(
            std::fs::read(root.join("config.toml")).unwrap(),
            original,
            "existing config.toml must stay intact"
        );
        assert!(
            !root.join("config.toml.bak").exists(),
            ".bak must not be created when config.toml is rejected"
        );
        assert!(
            lib.favorites().tracks.is_empty(),
            "favorites must not be mutated when config.toml fails"
        );
    }

    let _ = std::fs::remove_dir_all(&root);
}

#[tokio::test]
async fn restore_writes_atomically_and_fails_when_bak_copy_fails_702() {
    let (base, root, _lib) = spawn_server("bak-atomic").await;
    let http = reqwest::Client::new();

    // Hard link sees any in-place write (non-atomic overwrite).
    let old_link = root.join("old.toml");
    std::fs::hard_link(root.join("config.toml"), &old_link).unwrap();
    let before = std::fs::read(&old_link).unwrap();

    let mut z1 = ZipWriter::new();
    z1.add_file("config.toml", b"port = 4000\nvolume = 55\n");
    let resp = http
        .post(format!("{base}/api/settings/restore"))
        .header("content-type", "application/zip")
        .body(z1.finish())
        .send()
        .await
        .unwrap();
    assert_eq!(resp.status(), 200);
    assert_eq!(
        std::fs::read(&old_link).unwrap(),
        before,
        "config.toml was rewritten in place instead of write_atomic"
    );
    assert!(
        std::fs::read_to_string(root.join("config.toml"))
            .unwrap()
            .contains("volume = 55")
    );
    assert_eq!(std::fs::read(root.join("config.toml.bak")).unwrap(), before);

    // Force .bak copy to fail by placing a directory at config.toml.bak.
    std::fs::remove_file(root.join("config.toml.bak")).unwrap();
    std::fs::create_dir_all(root.join("config.toml.bak")).unwrap();

    let mut z2 = ZipWriter::new();
    z2.add_file("config.toml", b"port = 5000\nvolume = 99\n");
    let resp = http
        .post(format!("{base}/api/settings/restore"))
        .header("content-type", "application/zip")
        .body(z2.finish())
        .send()
        .await
        .unwrap();
    assert_eq!(resp.status(), 400, "failed .bak copy must abort restore");
    assert!(
        std::fs::read_to_string(root.join("config.toml"))
            .unwrap()
            .contains("volume = 55"),
        "config.toml must stay untouched when .bak copy fails"
    );

    let _ = std::fs::remove_dir_all(&root);
}

#[tokio::test]
async fn restore_uses_config_restore_sink_and_propagates_rejection_702() {
    let root = unique_tmp("bak-sink");
    let music = root.join("music");
    std::fs::create_dir_all(&music).unwrap();
    let original = b"port = 3000\nvolume = 42\n";
    std::fs::write(root.join("config.toml"), original).unwrap();
    let src = Source::new_local("local1", music.to_str().unwrap());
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
    let seen: Arc<Mutex<Vec<Vec<u8>>>> = Arc::new(Mutex::new(Vec::new()));
    let seen2 = seen.clone();
    let mut state = AppState::new(engine, library.clone(), sources, updater, root.clone());
    state.config_restore_sink = Some(Arc::new(move |bytes: &[u8]| {
        seen2.lock().unwrap().push(bytes.to_vec());
        if bytes.starts_with(b"port = ") {
            Ok(false)
        } else {
            Err("TOML invalide".into())
        }
    }));

    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    tokio::spawn(async move {
        axum::serve(listener, router(state)).await.unwrap();
    });
    let base = format!("http://{addr}");
    let http = reqwest::Client::new();

    // Rejected by sink -> 400 and favorites untouched.
    let mut z_bad = ZipWriter::new();
    z_bad.add_file(
        "data/favorites.json",
        br#"{"tracks":["t-bad"],"albums":[],"artists":[],"radios":[]}"#,
    );
    z_bad.add_file("config.toml", b"broken = [");
    let resp = http
        .post(format!("{base}/api/settings/restore"))
        .header("content-type", "application/zip")
        .body(z_bad.finish())
        .send()
        .await
        .unwrap();
    assert_eq!(resp.status(), 400);
    assert!(library.favorites().tracks.is_empty());
    assert_eq!(std::fs::read(root.join("config.toml")).unwrap(), original);

    // Accepted by sink -> 200 and config_restored = true.
    let mut z_ok = ZipWriter::new();
    z_ok.add_file("config.toml", b"port = 3001\n");
    let resp = http
        .post(format!("{base}/api/settings/restore"))
        .header("content-type", "application/zip")
        .body(z_ok.finish())
        .send()
        .await
        .unwrap();
    assert_eq!(resp.status(), 200);
    let body: serde_json::Value = resp.json().await.unwrap();
    assert_eq!(body["config_restored"], true);
    assert_eq!(seen.lock().unwrap().len(), 2);

    let _ = std::fs::remove_dir_all(&root);
}
