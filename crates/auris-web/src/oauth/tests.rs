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

#[test]
fn provider_defaults() {
    let p = provider_for(&tidal_source(None, None, None)).unwrap();
    assert_eq!(p.client_id, flow::DEFAULT_TIDAL_CLIENT_ID);
    assert_eq!(p.authorize_endpoint, "https://login.tidal.com/authorize");
    // #512 — login.tidal.com/api/oauth2/token is DataDome-walled for
    // server-side POSTs; auth.tidal.com answers plain JSON.
    assert_eq!(p.token_url, "https://auth.tidal.com/v1/oauth2/token");
    assert_eq!(p.scope.as_deref(), Some(flow::DEFAULT_TIDAL_SCOPE));
    // #512 — Tidal rejects non-registered redirect URIs (error 1005), so the
    // default redirect host is loopback, not the LAN IP.
    assert_eq!(p.redirect_host, "127.0.0.1");
    assert_eq!(p.redirect_port, None);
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
        None,
        None,
        None,
        Some("localhost"),
        Some(9095),
        Some("r_usr w_usr"),
    ))
    .unwrap();
    assert_eq!(p.redirect_host, "localhost");
    assert_eq!(p.redirect_port, Some(9095));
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
