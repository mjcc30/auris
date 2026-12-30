//! Tidal source settings and construction.

use super::*;

// #516 — no hardcoded client_id: a refreshable OAuth session on a source
// without `client_id` must fail with a clear developer.tidal.com hint.
#[test]
fn refresh_without_client_id_reports_missing_client_id() {
    let dir = std::env::temp_dir().join(format!("auris-tidal-nocid-{}", std::process::id()));
    let path = crate::oauth::session_path(&dir, "t1").unwrap();
    crate::oauth::save_session(
        &path,
        &crate::oauth::OAuthTokens {
            access_token: "AT".into(),
            refresh_token: Some("RT".into()),
            token_type: "Bearer".into(),
            expires_in: Some(3600),
            scope: None,
            obtained_at: 1000,
            qobuz_user_auth_token: None,
            qobuz_app_id: None,
            qobuz_app_secret: None,
        },
    )
    .unwrap();
    let src = Source {
        id: "t1".into(),
        name: "Tidal".into(),
        kind: SourceKind::Tidal {
            token: None,
            session_id: None,
            quality: "lossless".into(),
            client_id: None,
            api_base: None,
            auth_base: None,
            token_url: None,
            oauth_redirect_host: None,
            oauth_port: None,
            oauth_scope: None,
        },
        enabled: true,
    };
    let err = TidalSource::new_with_data_dir(src, Some(&dir))
        .err()
        .unwrap();
    let msg = format!("{err}");
    assert!(msg.contains("client_id"), "{msg}");
    assert!(msg.contains("developer.tidal.com"), "{msg}");
    std::fs::remove_dir_all(&dir).ok();
}

#[test]
fn source_kind_serde() {
    let src: Source = serde_json::from_str(
        r#"{"id":"t","name":"Tidal","enabled":true,"kind":"tidal","token":"abc"}"#,
    )
    .unwrap();
    match &src.kind {
        SourceKind::Tidal {
            quality,
            session_id,
            api_base,
            ..
        } => {
            assert_eq!(quality, "lossless");
            assert!(session_id.is_none());
            assert!(api_base.is_none());
        }
        _ => panic!("attendu Tidal"),
    }
    let s = serde_json::to_string(&src).unwrap();
    assert!(s.contains(r#""kind":"tidal""#), "{s}");
}
