use super::*;

fn tidal_source(
    client_id: Option<&str>,
    auth_base: Option<&str>,
    token_url: Option<&str>,
) -> Source {
    tidal_source_full(client_id, auth_base, token_url, None, None, None)
}

#[allow(clippy::too_many_arguments)]
fn tidal_source_full(
    client_id: Option<&str>,
    auth_base: Option<&str>,
    token_url: Option<&str>,
    redirect_host: Option<&str>,
    redirect_port: Option<u16>,
    scope: Option<&str>,
) -> Source {
    Source {
        id: "t1".into(),
        name: "Tidal".into(),
        kind: SourceKind::Tidal {
            token: None,
            session_id: None,
            quality: "lossless".into(),
            client_id: client_id.map(|s| s.to_string()),
            api_base: None,
            auth_base: auth_base.map(|s| s.to_string()),
            token_url: token_url.map(|s| s.to_string()),
            oauth_redirect_host: redirect_host.map(|s| s.to_string()),
            oauth_port: redirect_port,
            oauth_scope: scope.map(|s| s.to_string()),
        },
        enabled: true,
    }
}

// #516 — no hardcoded client_id (Jamendo-style per-source field): without
// one, the OAuth provider config is an explicit error pointing at the portal.
#[test]
fn provider_requires_client_id() {
    let err = provider_for(&tidal_source(None, None, None)).err().unwrap();
    let msg = format!("{err}");
    assert!(msg.contains("client_id"), "unexpected error: {msg}");
    assert!(
        msg.contains("developer.tidal.com"),
        "unexpected error: {msg}"
    );
}

#[test]
fn provider_defaults_with_client_id() {
    let p = provider_for(&tidal_source(Some("CID"), None, None)).unwrap();
    assert_eq!(p.client_id, "CID");
    assert_eq!(p.authorize_endpoint, "https://login.tidal.com/authorize");
    // #512 — login.tidal.com/api/oauth2/token is DataDome-walled for
    // server-side POSTs; auth.tidal.com answers plain JSON.
    assert_eq!(p.token_url, "https://auth.tidal.com/v1/oauth2/token");
    assert_eq!(p.scope.as_deref(), Some(flow::DEFAULT_TIDAL_SCOPE));
    // `w_sub` is not a scope of Tidal's published API (tidal-api-oas.json).
    assert_eq!(flow::DEFAULT_TIDAL_SCOPE, "r_usr w_usr");
    // #512 — Tidal rejects non-registered redirect URIs (error 1005), so the
    // default redirect host is loopback, not the LAN IP.
    assert_eq!(p.redirect_host, "127.0.0.1");
    // fixed port, the one the UI tells to register: http://127.0.0.1:9095/callback
    assert_eq!(p.redirect_port, 9095);
}

#[test]
fn provider_overrides() {
    let p = provider_for(&tidal_source(
        Some("MYID"),
        Some("http://127.0.0.1:9999/"),
        Some("http://127.0.0.1:9999/token"),
    ))
    .unwrap();
    assert_eq!(p.client_id, "MYID");
    assert_eq!(p.authorize_endpoint, "http://127.0.0.1:9999/authorize");
    assert_eq!(p.token_url, "http://127.0.0.1:9999/token");
}
// #512 — the redirect host/port/scope of the authorize URL must come from
// the source config so they can match the redirect URIs registered on the
// developer.tidal.com app.
#[test]
fn provider_redirect_and_scope_overrides() {
    let p = provider_for(&tidal_source_full(
        Some("CID"),
        None,
        None,
        Some("localhost"),
        Some(9096),
        Some("r_usr w_usr"),
    ))
    .unwrap();
    assert_eq!(p.redirect_host, "localhost");
    assert_eq!(p.redirect_port, 9096);
    assert_eq!(p.scope.as_deref(), Some("r_usr w_usr"));
}

#[test]
fn provider_rejects_non_oauth_source() {
    let src = Source {
        id: "a".into(),
        name: "Archive".into(),
        kind: SourceKind::Archive,
        enabled: true,
    };
    assert!(provider_for(&src).is_err());
}

fn tokens(
    access: &str,
    refresh: Option<&str>,
    obtained_at: u64,
    expires_in: Option<u64>,
) -> flow::OAuthTokens {
    flow::OAuthTokens {
        access_token: access.into(),
        refresh_token: refresh.map(|s| s.to_string()),
        token_type: "Bearer".into(),
        expires_in,
        scope: None,
        obtained_at,
        qobuz_user_auth_token: None,
        qobuz_app_id: None,
        qobuz_app_secret: None,
    }
}

// #290 — status exposed to the UI: canRefresh tells whether auto-renewal is
// possible, expired drives the "Reconnect" button.
#[test]
fn status_json_shape() {
    // OAuth session with refresh_token, not expired (obtained at 1000, TTL 3600)
    let s = tokens("AT", Some("RT"), 1000, Some(3600));
    let v = status_json(Some(&s), false, false, 2000);
    assert_eq!(v["connected"], true);
    assert_eq!(v["expiresAt"], 4600);
    assert_eq!(v["expired"], false);
    assert_eq!(v["canRefresh"], true);
    assert_eq!(v["pending"], false);
    // expired session (now = 5000 > 4600)
    let v = status_json(Some(&s), false, true, 5000);
    assert_eq!(v["expired"], true);
    assert_eq!(v["canRefresh"], true);
    // session without refresh_token (e.g. pasted Qobuz token #289)
    let q = tokens("", None, 1000, None);
    let v = status_json(Some(&q), false, false, 2000);
    assert_eq!(v["connected"], true);
    assert_eq!(v["canRefresh"], false);
    // legacy token in config, no session file
    let v = status_json(None, true, false, 2000);
    assert_eq!(v["connected"], true);
    assert_eq!(v["expired"], false);
    assert_eq!(v["canRefresh"], false);
    // rien du tout
    let v = status_json(None, false, false, 2000);
    assert_eq!(v["connected"], false);
    assert_eq!(v["expired"], serde_json::Value::Null);
    assert_eq!(v["canRefresh"], false);
}

// With a fixed redirect port, a second « Connecter » must stop the first
// flow and free its port instead of failing on a busy port.
#[tokio::test]
async fn cancel_stops_pending_flow_and_frees_its_port() {
    // The flow's listener is freed when its task drops it. Checked with a drop
    // witness, not by binding the port again: a parallel test may get that
    // port from the OS in between (#761).
    struct Dropped(std::sync::Arc<std::sync::atomic::AtomicBool>);
    impl Drop for Dropped {
        fn drop(&mut self) {
            self.0.store(true, std::sync::atomic::Ordering::SeqCst);
        }
    }
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let freed = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false));
    let witness = Dropped(freed.clone());
    let task = tokio::spawn(async move {
        let _held = (listener, witness);
        std::future::pending::<()>().await;
    });
    let hub = OAuthHub::new();
    hub.pending.lock().unwrap().insert("t1".into(), task);
    hub.cancel("t1").await;
    assert!(hub.pending.lock().unwrap().is_empty());
    assert!(
        freed.load(std::sync::atomic::Ordering::SeqCst),
        "the flow's listener is still held"
    );
    hub.cancel("t1").await; // no flow: no-op
}

// #614 — a panic with the pending flows held must not block « Connecter »
// until the restart, and the flow it left can still be stopped.
#[tokio::test]
async fn a_panic_does_not_block_the_next_sign_in() {
    let hub = OAuthHub::new();
    let flow = tokio::spawn(std::future::pending::<()>());
    let stopped = flow.abort_handle();
    let held = hub.clone();
    let bug = tokio::spawn(async move {
        let mut pending = held.pending.lock().unwrap();
        pending.insert("t1".into(), flow);
        panic!("simulated bug");
    });
    assert!(bug.await.unwrap_err().is_panic());
    assert!(hub.pending.is_poisoned());

    hub.cancel("t1").await;
    assert!(stopped.is_finished());
    assert!(!hub.pending.is_poisoned());
}

// #614 — signing out while the browser is still on the provider's page: the
// redirect that arrives afterwards must not store a session.
#[tokio::test]
async fn signing_out_stops_a_sign_in_in_progress() {
    // The provider's token endpoint, played locally.
    let fake = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let base = format!("http://{}", fake.local_addr().unwrap());
    let provider = Router::new().route(
        "/token",
        post(|| async {
            Json(serde_json::json!({
                "access_token": "AT",
                "token_type": "Bearer",
                "expires_in": 3600,
            }))
        }),
    );
    tokio::spawn(async move { axum::serve(fake, provider).await.unwrap() });

    let mut src = tidal_source_full(
        Some("CID"),
        Some(&base),
        Some(&format!("{base}/token")),
        None,
        Some(0), // any free port
        None,
    );
    if let SourceKind::Tidal { api_base, .. } = &mut src.kind {
        *api_base = Some(base.clone());
    }
    let dir = std::env::temp_dir().join(format!("auris-oauth-logout-{}", std::process::id()));
    let sources = Arc::new(auris_sources::SourcesManager::new(vec![src]).unwrap());
    let library = auris_library::Library::open(&dir.join("db"), sources.clone()).unwrap();
    let state = AppState::new(
        auris_player::PlayerEngine::start(sources.clone(), None, 80, false),
        Arc::new(library),
        sources,
        Arc::new(auris_updater::Updater::new(Default::default())),
        dir.clone(),
    );

    let Ok(Json(start)) = start_flow(state.clone(), "t1".into(), Ipv4Addr::LOCALHOST.into()).await
    else {
        panic!("the sign-in did not start");
    };
    let flow = state.oauth.pending.lock().unwrap()["t1"].abort_handle();
    assert!(
        oauth_logout(State(state.clone()), Path("t1".into()))
            .await
            .is_ok()
    );

    // The person finishes in the browser; refused once the flow is stopped.
    let nonce = start.authorize_url.split("state=").nth(1).unwrap();
    let nonce = nonce.split('&').next().unwrap();
    let _ = reqwest::get(format!("{}?code=abc&state={nonce}", start.redirect_uri)).await;
    tokio::time::timeout(Duration::from_secs(10), async {
        while !flow.is_finished() {
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
    })
    .await
    .expect("the sign-in never ended");

    let stored = flow::session_path(&dir, "t1").unwrap().exists();
    let _ = std::fs::remove_dir_all(&dir);
    assert!(!stored, "a session was stored after the sign-out");
}

// #507 — contract lock: the UI reads `authorizeUrl` / `redirectUri` (camelCase,
// see ui/src/api.ts oauthStart). A snake_case regression here made « Connecter »
// open about:blank (window.open(undefined)) against the real backend.
#[test]
fn start_response_json_keys_are_camel_case() {
    let r = StartResponse {
        authorize_url: "https://login.tidal.com/authorize?x=1".into(),
        redirect_uri: "http://192.0.2.10:4242/callback".into(),
        port: 4242,
    };
    let v = serde_json::to_value(&r).unwrap();
    assert_eq!(v["authorizeUrl"], "https://login.tidal.com/authorize?x=1");
    assert_eq!(v["redirectUri"], "http://192.0.2.10:4242/callback");
    assert_eq!(v["port"], 4242);
    assert!(v.get("authorize_url").is_none(), "snake_case leaked: {v}");
    assert!(v.get("redirect_uri").is_none(), "snake_case leaked: {v}");
}
