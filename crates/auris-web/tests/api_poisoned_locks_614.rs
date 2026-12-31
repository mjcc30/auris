//! A panic while a shared lock is held must not block the API until the
//! restart (#614), nor open what an access token protects.

use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};

use auris_core::Source;
use auris_library::Library;
use auris_player::PlayerEngine;
use auris_sources::SourcesManager;
use auris_updater::{Updater, UpdaterConfig};
use auris_web::cast::{self, AppStatus, ConnState, ReceiverStatus};
use auris_web::{AppState, router};
use axum::extract::State;
use axum::routing::get;
use serde_json::json;

const TOKEN: &str = "motdepasse-solide-614";

fn app_state() -> AppState {
    static SEQ: AtomicU64 = AtomicU64::new(0);
    let n = SEQ.fetch_add(1, Ordering::Relaxed);
    let root = std::env::temp_dir().join(format!("auris-poison-{}-{n}", std::process::id()));
    std::fs::create_dir_all(root.join("music")).unwrap();
    let src = Source::new_local("local1", root.join("music").to_str().unwrap());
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
    AppState::new(engine, library, sources, updater, root)
}

async fn panic_with_settings(State(s): State<AppState>) {
    let _held = s.settings.write().unwrap();
    panic!("simulated bug in a handler");
}

async fn panic_with_sessions(State(s): State<AppState>) {
    let _held = s.sessions.write().unwrap();
    panic!("simulated bug in a handler");
}

/// The real API, plus two buggy handlers on the same state.
async fn serve(state: AppState) -> String {
    let buggy = axum::Router::new()
        .route("/test/panic/settings", get(panic_with_settings))
        .route("/test/panic/sessions", get(panic_with_sessions))
        .with_state(state.clone());
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    tokio::spawn(async move {
        axum::serve(listener, router(state).merge(buggy))
            .await
            .unwrap();
    });
    format!("http://{addr}")
}

/// Status of a request; 500 when the handler panicked (closed connection).
async fn status(req: reqwest::RequestBuilder) -> u16 {
    req.send().await.map_or(500, |r| r.status().as_u16())
}

#[tokio::test]
async fn the_api_answers_after_a_handler_panicked_with_the_settings() {
    let state = app_state();
    let base = serve(state.clone()).await;
    let http = reqwest::Client::new();

    let boom = http.get(format!("{base}/test/panic/settings"));
    assert_eq!(status(boom).await, 500);
    assert!(state.settings.is_poisoned());

    for path in ["/api/settings", "/api/alarms", "/api/camilla/status"] {
        let answer = status(http.get(format!("{base}{path}"))).await;
        assert_eq!(answer, 200, "{path}");
    }
    let settings = http.get(format!("{base}/api/settings"));
    let settings: serde_json::Value = settings.send().await.unwrap().json().await.unwrap();
    let saved = http.put(format!("{base}/api/settings")).json(&settings);
    assert_eq!(status(saved).await, 200);
}

#[tokio::test]
async fn the_access_token_still_protects_the_api_after_a_panic() {
    let state = app_state();
    state.settings.write().unwrap().system.access_token = Some(TOKEN.into());
    let base = serve(state).await;
    let http = reqwest::Client::new();

    let boom = http.get(format!("{base}/test/panic/settings"));
    assert_eq!(status(boom).await, 500);

    let api = || http.get(format!("{base}/api/state"));
    assert_eq!(status(api()).await, 401);
    assert_eq!(status(api().bearer_auth("wrong")).await, 401);
    assert_eq!(status(api().bearer_auth(TOKEN)).await, 200);
}

#[tokio::test]
async fn a_panic_with_the_sessions_signs_everyone_out_and_sign_in_works() {
    let state = app_state();
    state.settings.write().unwrap().system.access_token = Some(TOKEN.into());
    let base = serve(state).await;
    let http = reqwest::Client::new();

    let sign_in = || async {
        let login = http.post(format!("{base}/api/auth/login"));
        let answer = login.json(&json!({ "token": TOKEN })).send().await.ok()?;
        let cookie = answer.headers().get("set-cookie")?.to_str().ok()?;
        Some(cookie.split(';').next()?.to_string())
    };
    let api = |cookie: &str| {
        let req = http.get(format!("{base}/api/state"));
        req.header("cookie", cookie)
    };
    let before = sign_in().await.unwrap();
    assert_eq!(status(api(&before)).await, 200);

    let boom = http.get(format!("{base}/test/panic/sessions"));
    assert_eq!(status(boom).await, 500);

    // a sign-out may be what the panic interrupted: no session is trusted
    assert_eq!(status(api(&before)).await, 401);
    let after = sign_in().await.expect("sign-in works again");
    assert_eq!(status(api(&after)).await, 200);
    assert_eq!(status(api(&before)).await, 401);
}

#[tokio::test]
async fn cast_answers_after_its_background_task_panicked() {
    let mut state = app_state();
    let preset = ConnState {
        open: true,
        receiver: Some(ReceiverStatus {
            volume_level: Some(0.5),
            muted: false,
            apps: vec![AppStatus {
                app_id: cast::DEFAULT_MEDIA_RECEIVER_APP_ID.into(),
                display_name: "Default Media Receiver".into(),
                session_id: "s1".into(),
                transport_id: "web-3".into(),
            }],
        }),
        media: Some(cast::MediaStatusInfo {
            request_id: Some(9),
            media_session_id: Some(42),
            player_state: Some("PLAYING".into()),
            current_time: Some(0.0),
        }),
    };
    let connect = cast::mock_connector(Arc::new(Mutex::new(Vec::new())), preset);
    let connector: cast::Connector = Arc::new(move |device, conn| {
        let connect = connect.clone();
        Box::pin(async move {
            let link = connect(device, conn.clone()).await?;
            // the task that reads the device, with a bug
            let reader = tokio::spawn(async move {
                let _held = conn.write().unwrap();
                panic!("simulated bug in the reader task");
            });
            assert!(reader.await.unwrap_err().is_panic());
            Ok(link)
        })
    });
    state.cast = Arc::new(cast::CastHub::with_connector(
        state.engine.clone(),
        connector,
    ));
    let base = serve(state).await;
    let http = reqwest::Client::new();
    let post = |path: &str, body| http.post(format!("{base}{path}")).json(&body);

    let device = json!({ "host": "192.0.2.50", "name": "TV" });
    assert_eq!(status(post("/api/cast/add", device)).await, 200);
    let output = json!({ "id": "manual:192.0.2.50:8009" });
    assert_eq!(status(post("/api/cast/output", output)).await, 200);
    let devices = http.get(format!("{base}/api/cast/devices"));
    assert_eq!(status(devices).await, 200);
}
