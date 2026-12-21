//! Remote access (#850): `Secure` session cookie behind a TLS proxy, Funnel
//! guard (404 on `Tailscale-Funnel-Request`), and the read-only
//! `GET /api/remote-access` state. Sockets stay on 127.0.0.1.

use std::sync::Arc;

use auris_library::Library;
use auris_player::PlayerEngine;
use auris_sources::SourcesManager;
use auris_updater::{Updater, UpdaterConfig};
use auris_web::{AppState, router};

const TOKEN: &str = "motdepasse-solide-1";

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

async fn spawn_server(token: Option<&str>, behind_tls_proxy: bool) -> (String, AppState) {
    let root = unique_tmp("remote850");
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
    {
        let mut s = state.settings.write().unwrap();
        s.system.access_token = token.map(str::to_string);
        s.system.behind_tls_proxy = behind_tls_proxy;
    }
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    *state.bound_addr.write().unwrap() = Some(addr);
    let st = state.clone();
    tokio::spawn(async move {
        axum::serve(listener, router(st)).await.unwrap();
    });
    (format!("http://{addr}"), state)
}

async fn login_cookie(base: &str, forwarded_proto: Option<&str>) -> String {
    let mut req = reqwest::Client::new()
        .post(format!("{base}/api/auth/login"))
        .json(&serde_json::json!({ "token": TOKEN }));
    if let Some(p) = forwarded_proto {
        req = req.header("X-Forwarded-Proto", p);
    }
    let resp = req.send().await.unwrap();
    assert_eq!(resp.status(), 200);
    resp.headers()["set-cookie"].to_str().unwrap().to_string()
}

fn has_secure(cookie: &str) -> bool {
    cookie.split(';').any(|a| a.trim() == "Secure")
}

#[tokio::test]
async fn cookie_without_secure_over_local_http() {
    let (base, _s) = spawn_server(Some(TOKEN), false).await;
    let c = login_cookie(&base, None).await;
    assert!(c.starts_with("auris_session="), "{c}");
    assert!(c.contains("HttpOnly"), "{c}");
    assert!(!has_secure(&c), "{c}");
    // a proxy that says "http" does not make it Secure either
    assert!(!has_secure(&login_cookie(&base, Some("http")).await));
}

#[tokio::test]
async fn cookie_secure_with_forwarded_proto_https() {
    let (base, _s) = spawn_server(Some(TOKEN), false).await;
    assert!(has_secure(&login_cookie(&base, Some("https")).await));
    assert!(has_secure(&login_cookie(&base, Some("HTTPS, http")).await));
}

#[tokio::test]
async fn cookie_secure_when_behind_tls_proxy_setting() {
    let (base, _s) = spawn_server(Some(TOKEN), true).await;
    assert!(has_secure(&login_cookie(&base, None).await));
}

#[tokio::test]
async fn logout_cookie_follows_the_same_rule() {
    let (base, _s) = spawn_server(Some(TOKEN), false).await;
    let http = reqwest::Client::new();
    let out = |proto: Option<&'static str>| {
        let mut r = http.post(format!("{base}/api/auth/logout"));
        if let Some(p) = proto {
            r = r.header("X-Forwarded-Proto", p);
        }
        async move {
            let resp = r.send().await.unwrap();
            resp.headers()["set-cookie"].to_str().unwrap().to_string()
        }
    };
    let plain = out(None).await;
    assert!(
        plain.contains("Max-Age=0") && !has_secure(&plain),
        "{plain}"
    );
    let tls = out(Some("https")).await;
    assert!(tls.contains("Max-Age=0") && has_secure(&tls), "{tls}");
}

#[tokio::test]
async fn funnel_requests_get_404_everywhere() {
    for token in [None, Some(TOKEN)] {
        let (base, _s) = spawn_server(token, false).await;
        let http = reqwest::Client::new();
        for path in [
            "/",
            "/api/state",
            "/api/auth/status",
            "/api/remote-access",
            "/share/abc",
            "/dlna/desc.xml",
            "/index.html",
        ] {
            let resp = http
                .get(format!("{base}{path}"))
                .header("Tailscale-Funnel-Request", "?1")
                .send()
                .await
                .unwrap();
            assert_eq!(resp.status(), 404, "{path} token={token:?}");
            assert_eq!(resp.text().await.unwrap(), "", "{path}: bare 404");
        }
        // login is not reachable through Funnel either
        let resp = http
            .post(format!("{base}/api/auth/login"))
            .header("tailscale-funnel-request", "?1")
            .json(&serde_json::json!({ "token": TOKEN }))
            .send()
            .await
            .unwrap();
        assert_eq!(resp.status(), 404);
    }
}

#[tokio::test]
async fn without_the_funnel_header_nothing_changes() {
    let (base, _s) = spawn_server(None, false).await;
    let http = reqwest::Client::new();
    for path in ["/api/state", "/api/auth/status", "/api/remote-access"] {
        let resp = http.get(format!("{base}{path}")).send().await.unwrap();
        assert_eq!(resp.status(), 200, "{path}");
    }
    let (base, _s) = spawn_server(Some(TOKEN), false).await;
    let resp = http.get(format!("{base}/api/state")).send().await.unwrap();
    assert_eq!(resp.status(), 401, "token still enforced");
}

#[tokio::test]
async fn tailscale_action_routes_are_behind_auth_and_the_funnel_guard_874() {
    // The four #874 routes, none of which may run without authentication.
    const ROUTES: [(&str, &str); 4] = [
        ("GET", "/api/remote-access/tailscale/status"),
        ("POST", "/api/remote-access/tailscale/install"),
        ("POST", "/api/remote-access/tailscale/up"),
        ("POST", "/api/remote-access/tailscale/serve"),
    ];
    let (base, _s) = spawn_server(Some(TOKEN), false).await;
    let http = reqwest::Client::new();
    for (method, path) in ROUTES {
        let req = if method == "GET" {
            http.get(format!("{base}{path}"))
        } else {
            http.post(format!("{base}{path}"))
        };
        let resp = req.send().await.unwrap();
        assert_eq!(resp.status(), 401, "{method} {path} without a token");
        // Funnel requests get the bare 404 before auth, like every route.
        let req = if method == "GET" {
            http.get(format!("{base}{path}"))
        } else {
            http.post(format!("{base}{path}"))
        };
        let resp = req
            .header("Tailscale-Funnel-Request", "?1")
            .send()
            .await
            .unwrap();
        assert_eq!(resp.status(), 404, "{method} {path} through Funnel");
    }
}

#[tokio::test]
async fn tailscale_status_keeps_its_shape_874() {
    // Read-only probe of the machine running the tests: only the shape is
    // pinned, never the installed state.
    let (base, _s) = spawn_server(None, false).await;
    let http = reqwest::Client::new();
    let v: serde_json::Value = http
        .get(format!("{base}/api/remote-access/tailscale/status"))
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    assert!(v["installed"].is_boolean(), "{v}");
    assert!(v["path"].is_string(), "{v}");
    assert!(v["managed_path"].is_string(), "{v}");
    assert!(
        ["data", "path"].contains(&v["source"].as_str().unwrap_or("")),
        "{v}"
    );
    if v["installed"] == true {
        assert!(v["version"].is_string(), "{v}");
    }
}

#[tokio::test]
async fn remote_access_reports_state_and_security() {
    let (base, state) = spawn_server(None, true).await;
    let port = state.bound_addr.read().unwrap().unwrap().port();
    let http = reqwest::Client::new();
    let v: serde_json::Value = http
        .get(format!("{base}/api/remote-access"))
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    // The machine running the tests decides which state; the shape is fixed.
    let st = v["state"].as_str().unwrap();
    assert!(
        ["not_installed", "stopped", "not_published", "ready"].contains(&st),
        "{st}"
    );
    assert_eq!(v["auris_port"], port);
    assert_eq!(v["security"]["token_configured"], false);
    assert_eq!(v["security"]["behind_tls_proxy"], true);
    let ids: Vec<_> = v["commands"]
        .as_array()
        .unwrap()
        .iter()
        .map(|c| c["id"].as_str().unwrap())
        .collect();
    assert_eq!(ids, ["install", "up", "serve"]);
    assert_eq!(v["url"].is_string(), st == "ready");
    assert!(
        v["commands"][2]["command"]
            .as_str()
            .unwrap()
            .ends_with(&format!("http://127.0.0.1:{port}"))
    );

    // behind the access token like the rest of the API
    let (base, _s) = spawn_server(Some(TOKEN), false).await;
    let resp = http
        .get(format!("{base}/api/remote-access"))
        .send()
        .await
        .unwrap();
    assert_eq!(resp.status(), 401);
    let v: serde_json::Value = http
        .get(format!("{base}/api/remote-access"))
        .bearer_auth(TOKEN)
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    assert_eq!(v["security"]["token_configured"], true);
}
