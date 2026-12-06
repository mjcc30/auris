use super::*;

fn tidal_source(
    client_id: Option<&str>,
    auth_base: Option<&str>,
    token_url: Option<&str>,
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
        },
        enabled: true,
    }
}

#[test]
fn provider_defaults() {
    let p = provider_for(&tidal_source(None, None, None)).unwrap();
    assert_eq!(p.client_id, flow::DEFAULT_TIDAL_CLIENT_ID);
    assert_eq!(p.authorize_endpoint, "https://login.tidal.com/authorize");
    assert_eq!(p.token_url, flow::DEFAULT_TIDAL_TOKEN_URL);
    assert_eq!(p.scope.as_deref(), Some(flow::DEFAULT_TIDAL_SCOPE));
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
