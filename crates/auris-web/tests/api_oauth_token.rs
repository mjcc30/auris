//! Integration tests of `POST /api/sources/{id}/oauth/token` (#289 — Qobuz
//! pasted token; Qobuz has no public OAuth redirect). The Qobuz API is
//! mocked locally: `GET /user/get` accepts only the `GOOD` token.

use std::sync::Arc;

use auris_core::{Source, SourceKind};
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
    std::env::temp_dir().join(format!(
        "auris-qobustoken-{tag}-{}-{nanos}-{n}",
        std::process::id()
    ))
}

async fn spawn_mock_qobuz() -> String {
    fn good_token(headers: &axum::http::HeaderMap) -> bool {
        headers
            .get("X-User-Auth-Token")
            .and_then(|v| v.to_str().ok())
            .unwrap_or("")
            == "GOOD"
    }
    let app = axum::Router::new()
        .route(
            "/user/get",
            axum::routing::get(|headers: axum::http::HeaderMap| async move {
                if good_token(&headers) {
                    (
                        axum::http::StatusCode::OK,
                        axum::Json(serde_json::json!({
                            "id": "424242",
                            "credential": { "email": "testeur@example.com" }
                        })),
                    )
                } else {
                    (
                        axum::http::StatusCode::UNAUTHORIZED,
                        axum::Json(serde_json::json!({ "message": "bad token" })),
                    )
                }
            }),
        )
        // #538 — favorites listing used by test-playback when no trackId is given
        .route(
            "/favorite/getUserFavorites",
            axum::routing::get(|headers: axum::http::HeaderMap| async move {
                if good_token(&headers) {
                    (
                        axum::http::StatusCode::OK,
                        axum::Json(serde_json::json!({
                            "tracks": { "items": [
                                { "id": 123, "title": "So What",
                                  "performer": { "name": "Miles Davis" } }
                            ] }
                        })),
                    )
                } else {
                    (
                        axum::http::StatusCode::UNAUTHORIZED,
                        axum::Json(serde_json::json!({ "message": "bad token" })),
                    )
                }
            }),
        )
        // #538 — signed stream URL probe
        .route(
            "/track/getFileUrl",
            axum::routing::get(|headers: axum::http::HeaderMap| async move {
                if good_token(&headers) {
                    (
                        axum::http::StatusCode::OK,
                        axum::Json(serde_json::json!({
                            "url": "https://cdn.example.com/so-what.flac?sig=zzz",
                            "sampling_rate": 192000.0,
                            "bit_depth": 24.0
                        })),
                    )
                } else {
                    (
                        axum::http::StatusCode::UNAUTHORIZED,
                        axum::Json(serde_json::json!({ "message": "bad token" })),
                    )
                }
            }),
        );
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    tokio::spawn(async move {
        axum::serve(listener, app).await.unwrap();
    });
    format!("http://{addr}")
}

fn qobuz_source(api_base: String) -> Source {
    Source {
        id: "q1".into(),
        name: "Qobuz".into(),
        kind: SourceKind::Qobuz {
            user: String::new(),
            password: String::new(),
            quality: "hires".into(),
            app_id: None,
            app_secret: Some("mock".into()), // no web player lookup (#580)
            api_base: Some(api_base),
        },
        enabled: true,
    }
}

async fn spawn(api_base: String, with_qobuz: bool) -> (String, std::path::PathBuf) {
    let mut defs = vec![];
    if with_qobuz {
        defs.push(qobuz_source(api_base));
    }
    spawn_defs(defs, "web").await
}

async fn spawn_defs(mut defs: Vec<Source>, tag: &str) -> (String, std::path::PathBuf) {
    let root = unique_tmp(tag);
    let music = root.join("music");
    std::fs::create_dir_all(&music).unwrap();
    std::fs::write(music.join("t1.wav"), b"RIFF....").unwrap();

    defs.insert(0, Source::new_local("local1", music.to_str().unwrap()));
    let sources = Arc::new(SourcesManager::with_data_dir(defs, Some(root.clone())).unwrap());
    let library = Arc::new(Library::open(&root, sources.clone()).unwrap());
    let engine = PlayerEngine::start(sources.clone(), None, 80, false);
    let updater = Arc::new(Updater::new(UpdaterConfig {
        repo_owner: "mjcc30".into(),
        repo_name: "auris".into(),
        bin_name: "auris".into(),
        current_version: "0.9.0".into(),
        auto_check: false,
        ..Default::default()
    }));
    let state = AppState::new(engine, library, sources, updater, root.clone());
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    tokio::spawn(async move {
        axum::serve(listener, router(state)).await.unwrap();
    });
    (format!("http://{addr}"), root)
}

#[tokio::test]
async fn good_token_is_validated_persisted_and_reports_user() {
    let mock = spawn_mock_qobuz().await;
    let (base, root) = spawn(mock, true).await;
    let http = reqwest::Client::new();
    let resp = http
        .post(format!("{base}/api/sources/q1/oauth/token"))
        .json(&serde_json::json!({ "userAuthToken": "GOOD" }))
        .send()
        .await
        .unwrap();
    assert_eq!(resp.status(), 200);
    let v: serde_json::Value = resp.json().await.unwrap();
    assert_eq!(v["connected"], true);
    assert_eq!(v["user"], "testeur@example.com");
    // persisted in the local 0600 session file, never in config
    let session: serde_json::Value =
        serde_json::from_slice(&std::fs::read(root.join("oauth/q1.json")).unwrap()).unwrap();
    assert_eq!(session["qobuz_user_auth_token"], "GOOD");
}

#[tokio::test]
async fn bad_token_is_rejected_and_not_persisted() {
    let mock = spawn_mock_qobuz().await;
    let (base, root) = spawn(mock, true).await;
    let http = reqwest::Client::new();
    let resp = http
        .post(format!("{base}/api/sources/q1/oauth/token"))
        .json(&serde_json::json!({ "userAuthToken": "WRONG" }))
        .send()
        .await
        .unwrap();
    assert!(resp.status().is_client_error() || resp.status().is_server_error());
    assert!(!root.join("oauth/q1.json").exists());
}

#[tokio::test]
async fn token_endpoint_rejects_non_qobuz_source() {
    let mock = spawn_mock_qobuz().await;
    let (base, _root) = spawn(mock, false).await;
    let http = reqwest::Client::new();
    let resp = http
        .post(format!("{base}/api/sources/local1/oauth/token"))
        .json(&serde_json::json!({ "userAuthToken": "GOOD" }))
        .send()
        .await
        .unwrap();
    assert!(resp.status().is_client_error() || resp.status().is_server_error());
}

#[tokio::test]
async fn empty_token_is_rejected() {
    let mock = spawn_mock_qobuz().await;
    let (base, _root) = spawn(mock, true).await;
    let http = reqwest::Client::new();
    let resp = http
        .post(format!("{base}/api/sources/q1/oauth/token"))
        .json(&serde_json::json!({ "userAuthToken": "   " }))
        .send()
        .await
        .unwrap();
    assert!(resp.status().is_client_error() || resp.status().is_server_error());
}

#[tokio::test]
async fn test_playback_resolves_first_favorite_track_538() {
    let mock = spawn_mock_qobuz().await;
    let (base, _root) = spawn(mock, true).await;
    let http = reqwest::Client::new();
    // connect first: persists the GOOD token and rebuilds the backend
    let resp = http
        .post(format!("{base}/api/sources/q1/oauth/token"))
        .json(&serde_json::json!({ "userAuthToken": "GOOD" }))
        .send()
        .await
        .unwrap();
    assert_eq!(resp.status(), 200);
    // no trackId: the first audio favorite is probed
    let resp = http
        .post(format!("{base}/api/sources/q1/test-playback"))
        .json(&serde_json::json!({}))
        .send()
        .await
        .unwrap();
    assert_eq!(resp.status(), 200);
    let v: serde_json::Value = resp.json().await.unwrap();
    assert_eq!(v["ok"], true);
    assert_eq!(v["track_id"], "123");
    assert!(v["track"].as_str().unwrap().contains("So What"));
    assert_eq!(v["format"]["kind"], "pcm");
    assert_eq!(v["format"]["sample_rate"], 192000);
    assert_eq!(v["format"]["bits"], 24);
    // the signed URL must never leak to the caller
    assert!(v.get("url").is_none());
}

#[tokio::test]
async fn test_playback_with_explicit_track_id_538() {
    let mock = spawn_mock_qobuz().await;
    let (base, _root) = spawn(mock, true).await;
    let http = reqwest::Client::new();
    let resp = http
        .post(format!("{base}/api/sources/q1/oauth/token"))
        .json(&serde_json::json!({ "userAuthToken": "GOOD" }))
        .send()
        .await
        .unwrap();
    assert_eq!(resp.status(), 200);
    let resp = http
        .post(format!("{base}/api/sources/q1/test-playback"))
        .json(&serde_json::json!({ "trackId": "999" }))
        .send()
        .await
        .unwrap();
    assert_eq!(resp.status(), 200);
    let v: serde_json::Value = resp.json().await.unwrap();
    assert_eq!(v["ok"], true);
    assert_eq!(v["track_id"], "999");
    assert!(v["track"].is_null());
    assert!(v.get("url").is_none());
}

#[tokio::test]
async fn test_playback_without_connection_fails_538() {
    let mock = spawn_mock_qobuz().await;
    let (base, _root) = spawn(mock, true).await;
    let http = reqwest::Client::new();
    // no oauth/token call: the source has no session
    let resp = http
        .post(format!("{base}/api/sources/q1/test-playback"))
        .json(&serde_json::json!({}))
        .send()
        .await
        .unwrap();
    assert!(resp.status().is_client_error() || resp.status().is_server_error());
}

#[tokio::test]
async fn test_playback_unknown_source_fails_538() {
    let mock = spawn_mock_qobuz().await;
    let (base, _root) = spawn(mock, false).await;
    let http = reqwest::Client::new();
    let resp = http
        .post(format!("{base}/api/sources/nope/test-playback"))
        .json(&serde_json::json!({}))
        .send()
        .await
        .unwrap();
    assert!(resp.status().is_client_error() || resp.status().is_server_error());
}

// ---------- Tidal paste-token + test-playback (#540) ----------

/// Mock of the Tidal v1 API as it really answers: `GET /sessions` accepts only
/// the `Bearer GOOD` token (there is no `/users/me`), `GET /users/42` gives the
/// profile; favorites and playbackinfo are served for the user id 42 / track 999.
async fn spawn_mock_tidal() -> String {
    fn bearer_ok(headers: &axum::http::HeaderMap) -> bool {
        headers
            .get("Authorization")
            .and_then(|v| v.to_str().ok())
            .unwrap_or("")
            == "Bearer GOOD"
    }
    let manifest = base64_of_manifest();
    let app = axum::Router::new()
        .route(
            "/sessions",
            axum::routing::get(|headers: axum::http::HeaderMap| async move {
                if bearer_ok(&headers) {
                    (
                        axum::http::StatusCode::OK,
                        axum::Json(serde_json::json!({
                            "sessionId": "S", "userId": 42, "countryCode": "FR"
                        })),
                    )
                } else {
                    (
                        axum::http::StatusCode::UNAUTHORIZED,
                        axum::Json(serde_json::json!({ "userMessage": "Token expired" })),
                    )
                }
            }),
        )
        .route(
            "/users/42",
            axum::routing::get(|headers: axum::http::HeaderMap| async move {
                if bearer_ok(&headers) {
                    (
                        axum::http::StatusCode::OK,
                        axum::Json(serde_json::json!({
                            "id": 42, "username": "testeur", "email": "testeur@example.com",
                            "countryCode": "FR"
                        })),
                    )
                } else {
                    (
                        axum::http::StatusCode::UNAUTHORIZED,
                        axum::Json(serde_json::json!({ "userMessage": "Token expired" })),
                    )
                }
            }),
        )
        .route(
            "/users/42/favorites/tracks",
            axum::routing::get(|headers: axum::http::HeaderMap| async move {
                if bearer_ok(&headers) {
                    (
                        axum::http::StatusCode::OK,
                        axum::Json(serde_json::json!({
                            "items": [
                                { "id": 999, "title": "Test Track",
                                  "artist": { "name": "Artiste" },
                                  "audioQuality": "HI_RES_LOSSLESS" }
                            ]
                        })),
                    )
                } else {
                    (
                        axum::http::StatusCode::UNAUTHORIZED,
                        axum::Json(serde_json::json!({ "userMessage": "Token expired" })),
                    )
                }
            }),
        )
        .route(
            "/tracks/999/playbackinfopostpaywall",
            axum::routing::get(move |headers: axum::http::HeaderMap| {
                let manifest = manifest.clone();
                async move {
                    if bearer_ok(&headers) {
                        (
                            axum::http::StatusCode::OK,
                            axum::Json(serde_json::json!({
                                "audioQuality": "HI_RES_LOSSLESS",
                                "manifest": manifest,
                            })),
                        )
                    } else {
                        (
                            axum::http::StatusCode::UNAUTHORIZED,
                            axum::Json(serde_json::json!({ "userMessage": "Token expired" })),
                        )
                    }
                }
            }),
        );
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    tokio::spawn(async move {
        axum::serve(listener, app).await.unwrap();
    });
    format!("http://{addr}")
}

/// base64 of `{"urls":["https://cdn.example.com/x.flac"]}` (Tidal manifest).
fn base64_of_manifest() -> String {
    const B64: &str = "eyJ1cmxzIjpbImh0dHBzOi8vY2RuLmV4YW1wbGUuY29tL3gueGxhYyJdfQ==";
    B64.to_string()
}

fn tidal_source(api_base: String) -> Source {
    Source {
        id: "t1".into(),
        name: "Tidal".into(),
        kind: SourceKind::Tidal {
            token: None,
            session_id: None,
            quality: "hires".into(),
            client_id: Some("cid-mock".into()),
            api_base: Some(api_base),
            auth_base: None,
            token_url: None,
            oauth_redirect_host: None,
            oauth_port: None,
            oauth_scope: None,
        },
        enabled: true,
    }
}

#[tokio::test]
async fn tidal_token_is_validated_persisted_and_reports_user_540() {
    let mock = spawn_mock_tidal().await;
    let (base, root) = spawn_defs(vec![tidal_source(mock)], "tidatok").await;
    let http = reqwest::Client::new();
    let resp = http
        .post(format!("{base}/api/sources/t1/oauth/token"))
        .json(&serde_json::json!({ "accessToken": "GOOD", "refreshToken": "RT-1" }))
        .send()
        .await
        .unwrap();
    assert_eq!(resp.status(), 200);
    let v: serde_json::Value = resp.json().await.unwrap();
    assert_eq!(v["connected"], true);
    assert_eq!(v["user"], "testeur");
    // persisted in the local 0600 session file, never in config
    let session: serde_json::Value =
        serde_json::from_slice(&std::fs::read(root.join("oauth/t1.json")).unwrap()).unwrap();
    assert_eq!(session["access_token"], "GOOD");
    assert_eq!(session["refresh_token"], "RT-1");
    assert_eq!(session["token_type"], "Bearer");
}

#[tokio::test]
async fn tidal_bad_token_is_rejected_and_not_persisted_540() {
    let mock = spawn_mock_tidal().await;
    let (base, root) = spawn_defs(vec![tidal_source(mock)], "tidalbad").await;
    let http = reqwest::Client::new();
    let resp = http
        .post(format!("{base}/api/sources/t1/oauth/token"))
        .json(&serde_json::json!({ "accessToken": "WRONG" }))
        .send()
        .await
        .unwrap();
    assert!(resp.status().is_client_error() || resp.status().is_server_error());
    assert!(!root.join("oauth/t1.json").exists());
}

#[tokio::test]
async fn tidal_test_playback_resolves_first_favorite_540() {
    let mock = spawn_mock_tidal().await;
    let (base, _root) = spawn_defs(vec![tidal_source(mock)], "tidalplay").await;
    let http = reqwest::Client::new();
    let resp = http
        .post(format!("{base}/api/sources/t1/oauth/token"))
        .json(&serde_json::json!({ "accessToken": "GOOD" }))
        .send()
        .await
        .unwrap();
    assert_eq!(resp.status(), 200);
    // no trackId: the first audio favorite is probed (playbackinfopostpaywall)
    let resp = http
        .post(format!("{base}/api/sources/t1/test-playback"))
        .json(&serde_json::json!({}))
        .send()
        .await
        .unwrap();
    assert_eq!(resp.status(), 200);
    let v: serde_json::Value = resp.json().await.unwrap();
    assert_eq!(v["ok"], true);
    assert_eq!(v["track_id"], "999");
    assert!(v["track"].as_str().unwrap().contains("Test Track"));
    assert_eq!(v["format"]["kind"], "pcm");
    // the signed URL must never leak to the caller
    assert!(v.get("url").is_none());
}

#[tokio::test]
async fn tidal_test_playback_without_connection_fails_540() {
    let mock = spawn_mock_tidal().await;
    let (base, _root) = spawn_defs(vec![tidal_source(mock)], "tidalnc").await;
    let http = reqwest::Client::new();
    let resp = http
        .post(format!("{base}/api/sources/t1/test-playback"))
        .json(&serde_json::json!({}))
        .send()
        .await
        .unwrap();
    assert!(resp.status().is_client_error() || resp.status().is_server_error());
}
