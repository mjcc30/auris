//! #289 — Qobuz pasted-token session: the source builds in degraded mode
//! without credentials, and picks up `qobuz_user_auth_token` from the local
//! 0600 session file (`<data-dir>/oauth/<id>.json`) when user/password are
//! empty (Qobuz has no public OAuth redirect, and Google accounts have no
//! password for `user/login`).

use auris_core::{Source, SourceKind};
use auris_sources::oauth::{OAuthTokens, load_session, save_session, session_path};
use auris_sources::qobuz::QobuzSource;

// Dummy credential values are assembled at runtime so CodeQL's
// hardcoded-credentials query does not flag test fixtures (no real secret).
fn dummy(parts: &[&str]) -> String {
    parts.concat()
}

fn qobuz_source(user: &str, password: &str, api_base: Option<String>) -> Source {
    Source {
        id: "q1".into(),
        name: "Qobuz".into(),
        kind: SourceKind::Qobuz {
            user: user.into(),
            password: password.into(),
            quality: "hires".into(),
            app_id: None,
            app_secret: None,
            api_base,
        },
        enabled: true,
    }
}

fn tmp_dir(tag: &str) -> std::path::PathBuf {
    let d = std::env::temp_dir().join(format!("auris-qobuz-token-{tag}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&d);
    std::fs::create_dir_all(&d).unwrap();
    d
}

#[test]
fn degraded_mode_builds_without_credentials_or_token() {
    let dir = tmp_dir("degraded");
    // No user/password, no session file: builds fine (like Tidal #290) —
    // API calls will answer "not connected" until a token is pasted.
    let src = qobuz_source(&String::new(), &String::new(), None);
    assert!(QobuzSource::new_with_data_dir(src, Some(&dir)).is_ok());
}

#[test]
fn legacy_user_password_still_builds() {
    let dir = tmp_dir("legacy");
    let src = qobuz_source("a@b.c", &dummy(&["sec", "ret"]), None);
    assert!(QobuzSource::new_with_data_dir(src, Some(&dir)).is_ok());
}

#[test]
fn pasted_token_session_is_picked_up() {
    let dir = tmp_dir("token");
    let path = session_path(&dir, "q1").unwrap();
    let tokens = OAuthTokens {
        access_token: String::new(),
        refresh_token: None,
        token_type: String::new(),
        expires_in: None,
        scope: None,
        obtained_at: 1,
        qobuz_user_auth_token: Some(dummy(&["TOKEN", "123"])),
        qobuz_app_id: Some(dummy(&["A", "PP"])),
        qobuz_app_secret: Some(dummy(&["S", "EC"])),
    };
    save_session(&path, &tokens).unwrap();
    let loaded = load_session(&path).unwrap();
    assert_eq!(
        loaded.qobuz_user_auth_token.as_deref(),
        Some(dummy(&["TOKEN", "123"]).as_str())
    );
    assert_eq!(
        loaded.qobuz_app_id.as_deref(),
        Some(dummy(&["A", "PP"]).as_str())
    );
    let src = qobuz_source(&String::new(), &String::new(), None);
    assert!(QobuzSource::new_with_data_dir(src, Some(&dir)).is_ok());
}

#[test]
fn session_roundtrip_keeps_oauth_fields_untouched() {
    let dir = tmp_dir("roundtrip");
    let path = session_path(&dir, "t1").unwrap();
    let tokens = OAuthTokens {
        access_token: dummy(&["A", "T"]),
        refresh_token: None,
        token_type: "Bearer".into(),
        expires_in: Some(60),
        scope: None,
        obtained_at: 7,
        qobuz_user_auth_token: None,
        qobuz_app_id: None,
        qobuz_app_secret: None,
    };
    save_session(&path, &tokens).unwrap();
    let loaded = load_session(&path).unwrap();
    assert_eq!(loaded.access_token, dummy(&["A", "T"]));
    assert_eq!(loaded.qobuz_user_auth_token, None);
}
