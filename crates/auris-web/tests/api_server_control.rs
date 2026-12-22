//! `POST /api/server/{stop,reload}` (#896): only a local, non-browser caller
//! with the access token may control the server process.

use std::net::SocketAddr;
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};

use auris_core::{ReloadReport, Source, SourceHealth, StopReply};
use auris_library::Library;
use auris_player::PlayerEngine;
use auris_sources::SourcesManager;
use auris_updater::{Updater, UpdaterConfig};
use auris_web::{AppState, ServerControl, router};
use axum::Extension;
use axum::extract::ConnectInfo;

/// How the server learns the peer address of a request.
enum Peer {
    /// The real one, as in production.
    Real,
    /// Another machine: the test client itself can only connect from loopback.
    Fake(&'static str),
    /// Not recorded at all.
    Unknown,
}

struct Fixture {
    base: String,
    stops: Arc<AtomicUsize>,
    reloads: Arc<AtomicUsize>,
}

fn app_state() -> AppState {
    static SEQ: AtomicUsize = AtomicUsize::new(0);
    let n = SEQ.fetch_add(1, Ordering::Relaxed);
    let root = std::env::temp_dir().join(format!("auris-ctl-{}-{n}", std::process::id()));
    let sources = Arc::new(SourcesManager::new(Vec::new()).unwrap());
    let library = Arc::new(Library::open(&root.join("db"), sources.clone()).unwrap());
    let engine = PlayerEngine::start(sources.clone(), None, 80, false);
    let updater = Arc::new(Updater::new(UpdaterConfig::default()));
    AppState::new(engine, library, sources, updater, root)
}

async fn spawn(token: Option<&str>, peer: Peer, reload_error: Option<&'static str>) -> Fixture {
    let mut state = app_state();
    state.settings.write().unwrap().system.access_token = token.map(str::to_string);

    let (stops, reloads) = (Arc::new(AtomicUsize::new(0)), Arc::new(AtomicUsize::new(0)));
    let (stop_calls, reload_calls) = (stops.clone(), reloads.clone());
    state.control = Some(ServerControl {
        stop: Arc::new(move || {
            stop_calls.fetch_add(1, Ordering::SeqCst);
            StopReply {
                pid: 42,
                args: vec!["serve".into()],
            }
        }),
        reload: Arc::new(move |_| {
            reload_calls.fetch_add(1, Ordering::SeqCst);
            match reload_error {
                Some(e) => Err(e.to_string()),
                None => Ok(ReloadReport {
                    applied: vec!["settings.playback.max_volume".into()],
                    restart_required: vec!["port".into()],
                }),
            }
        }),
    });

    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let base = format!("http://{}", listener.local_addr().unwrap());
    let app = router(state);
    tokio::spawn(async move {
        match peer {
            Peer::Real => {
                let app = app.into_make_service_with_connect_info::<SocketAddr>();
                axum::serve(listener, app).await.unwrap();
            }
            Peer::Fake(addr) => {
                let peer: SocketAddr = addr.parse().unwrap();
                let app = app.layer(Extension(ConnectInfo(peer)));
                axum::serve(listener, app).await.unwrap();
            }
            Peer::Unknown => axum::serve(listener, app).await.unwrap(),
        }
    });
    Fixture {
        base,
        stops,
        reloads,
    }
}

impl Fixture {
    async fn post(&self, path: &str, headers: &[(&str, &str)]) -> (u16, serde_json::Value) {
        let mut req = reqwest::Client::new().post(format!("{}{path}", self.base));
        for (name, value) in headers {
            req = req.header(*name, *value);
        }
        let resp = req.send().await.unwrap();
        let status = resp.status().as_u16();
        (status, resp.json().await.unwrap_or_default())
    }

    fn calls(&self) -> usize {
        self.stops.load(Ordering::SeqCst) + self.reloads.load(Ordering::SeqCst)
    }
}

const ROUTES: [&str; 2] = ["/api/server/stop", "/api/server/reload"];

#[tokio::test]
async fn a_local_caller_stops_and_reloads_the_server_896() {
    let f = spawn(None, Peer::Real, None).await;
    let (status, body) = f.post("/api/server/stop", &[]).await;
    assert_eq!((status, &body["pid"]), (200, &42.into()));
    assert_eq!(body["args"][0], "serve");
    let (status, body) = f.post("/api/server/reload", &[]).await;
    assert_eq!(status, 200);
    assert_eq!(body["applied"][0], "settings.playback.max_volume");
    assert_eq!(body["restart_required"][0], "port");
    assert_eq!(f.calls(), 2);
}

#[tokio::test]
async fn another_machine_gets_403_whatever_it_claims_896() {
    for peer in ["192.0.2.10:5000", "[2001:db8::1]:5000"] {
        let f = spawn(Some("secret-token"), Peer::Fake(peer), None).await;
        for route in ROUTES {
            let (status, _) = f
                .post(
                    route,
                    &[
                        ("authorization", "Bearer secret-token"),
                        ("x-forwarded-for", "127.0.0.1"),
                        ("x-real-ip", "127.0.0.1"),
                    ],
                )
                .await;
            assert_eq!(status, 403, "{peer} {route}");
        }
        assert_eq!(f.calls(), 0);
    }
}

#[tokio::test]
async fn an_unknown_peer_is_refused_896() {
    let f = spawn(None, Peer::Unknown, None).await;
    for route in ROUTES {
        assert_eq!(f.post(route, &[]).await.0, 403, "{route}");
    }
    assert_eq!(f.calls(), 0);
}

#[tokio::test]
async fn a_wrong_or_missing_token_gets_401_896() {
    let f = spawn(Some("secret-token"), Peer::Real, None).await;
    for route in ROUTES {
        assert_eq!(f.post(route, &[]).await.0, 401, "{route}");
        let wrong = [("authorization", "Bearer not-the-token")];
        assert_eq!(f.post(route, &wrong).await.0, 401, "{route}");
    }
    assert_eq!(f.calls(), 0);
    let right = [("authorization", "Bearer secret-token")];
    assert_eq!(f.post("/api/server/stop", &right).await.0, 200);
}

#[tokio::test]
async fn a_web_page_open_on_the_machine_cannot_reach_the_routes_896() {
    let f = spawn(None, Peer::Real, None).await;
    let port = f.base.rsplit(':').next().unwrap().to_string();
    let rebound = format!("evil.example:{port}");
    let rebound_origin = format!("http://{rebound}");
    let cases: Vec<Vec<(&str, &str)>> = vec![
        vec![("origin", "https://evil.example")],
        vec![("origin", "null")],
        // DNS rebinding: Origin and Host agree, on a name the attacker owns
        vec![("origin", &rebound_origin), ("host", &rebound)],
        vec![("host", &rebound)],
        // even the Auris UI: these routes are for the command line
        vec![("origin", &f.base)],
        vec![("sec-fetch-site", "cross-site")],
        // a reverse proxy on the same machine is a loopback peer
        vec![("x-forwarded-for", "192.0.2.10")],
        vec![("forwarded", "for=192.0.2.10")],
    ];
    for headers in &cases {
        for route in ROUTES {
            assert_eq!(f.post(route, headers).await.0, 403, "{route} {headers:?}");
        }
    }
    assert_eq!(f.calls(), 0);
}

#[tokio::test]
async fn a_refused_reload_says_why_896() {
    let f = spawn(None, Peer::Real, Some("line 3: expected `=`")).await;
    let (status, body) = f.post("/api/server/reload", &[]).await;
    assert_eq!(status, 400);
    assert_eq!(body["error"], "line 3: expected `=`");
}

#[tokio::test]
async fn a_get_never_controls_the_server_896() {
    let f = spawn(None, Peer::Real, None).await;
    for route in ROUTES {
        let resp = reqwest::get(format!("{}{route}", f.base)).await.unwrap();
        assert_eq!(resp.status(), 405, "{route}");
    }
    assert_eq!(f.calls(), 0);
}

#[test]
fn a_changed_source_loses_its_health_probe_896() {
    let state = app_state();
    let source = |id: &str, name: &str| Source {
        id: id.into(),
        ..Source::new_local(name, &std::env::temp_dir().to_string_lossy())
    };
    let (kept, old) = (source("kept", "kept"), source("changed", "old"));
    state.apply_sources(vec![kept.clone(), old]).unwrap();
    for id in ["kept", "changed"] {
        state.health.record(SourceHealth {
            source_id: id.into(),
            ok: true,
            latency_ms: None,
            bytes_read: None,
            detail: String::new(),
            checked_at: 0,
        });
    }
    let new = vec![kept, source("changed", "new")];
    state.apply_sources(new.clone()).unwrap();
    assert_eq!(state.sources.list(), new);
    assert!(state.health.get("kept").is_some());
    assert!(state.health.get("changed").is_none());
}

#[tokio::test]
async fn a_server_without_control_says_so_896() {
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let base = format!("http://{}", listener.local_addr().unwrap());
    let app = router(app_state()).into_make_service_with_connect_info::<SocketAddr>();
    tokio::spawn(async move { axum::serve(listener, app).await.unwrap() });
    for route in ROUTES {
        let url = format!("{base}{route}");
        let resp = reqwest::Client::new().post(url).send().await.unwrap();
        assert_eq!(resp.status(), 503, "{route}");
        let body: serde_json::Value = resp.json().await.unwrap();
        assert_eq!(body["error"], "server control is not available");
    }
}
