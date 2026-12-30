//! A panic while answering a request is an error 500 for this request, and the
//! server goes on (#1129). These tests run with the hook of the real server: a
//! panic that is not contained stops the whole test program.

use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};

use auris_core::Source;
use auris_library::Library;
use auris_player::PlayerEngine;
use auris_sources::SourcesManager;
use auris_updater::{Updater, UpdaterConfig};
use auris_web::{AppState, router};

const DETAIL: &str = "simulated bug, not for the client";

/// The real routes, with two injected functions that panic.
async fn serve() -> String {
    static HOOK: std::sync::Once = std::sync::Once::new();
    HOOK.call_once(auris_core::abort_on_panic);
    static SEQ: AtomicU64 = AtomicU64::new(0);
    let n = SEQ.fetch_add(1, Ordering::Relaxed);
    let root = std::env::temp_dir().join(format!("auris-panic-{}-{n}", std::process::id()));
    std::fs::create_dir_all(root.join("music")).unwrap();
    let src = Source::new_local("local1", root.join("music").to_str().unwrap());
    let sources = Arc::new(SourcesManager::new(vec![src]).unwrap());
    let library = Arc::new(Library::open(&root.join("db"), sources.clone()).unwrap());
    let engine = PlayerEngine::start(sources.clone(), None, 80, false);
    let updater = Arc::new(Updater::new(UpdaterConfig {
        auto_check: false,
        ..Default::default()
    }));
    let mut state = AppState::new(engine, library, sources, updater, root);
    state.device_lister = Some(Arc::new(|| panic!("{DETAIL}")));
    state.theme_fetch = Some(Arc::new(|_| panic!("{DETAIL}")));

    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let base = format!("http://{}", listener.local_addr().unwrap());
    tokio::spawn(async move { axum::serve(listener, router(state)).await.unwrap() });
    base
}

async fn assert_only_this_request_fails(path: &str) {
    let base = serve().await;
    for _ in 0..2 {
        let answer = reqwest::get(format!("{base}{path}")).await.unwrap();
        assert_eq!(answer.status(), 500, "{path}");
        let body = answer.text().await.unwrap();
        assert!(body.starts_with(r#"{"error":"#), "{body}");
        assert!(!body.contains("simulated"), "{body}");
    }
    let next = reqwest::get(format!("{base}/api/state")).await.unwrap();
    assert_eq!(next.status(), 200);
}

#[tokio::test]
async fn a_panic_in_a_handler_answers_500() {
    assert_only_this_request_fails("/api/audio/devices").await;
}

#[tokio::test]
async fn a_panic_in_the_blocking_part_of_a_handler_answers_500() {
    assert_only_this_request_fails("/api/themes/catalog?refresh=true").await;
}

/// Two real ones: a character of several bytes where the type of a packet is
/// expected, and a length that does not fit.
#[tokio::test]
async fn a_malformed_socket_io_packet_is_ignored() {
    let base = serve().await;
    let http = reqwest::Client::new();
    for body in ["é", "4é", "18446744073709551615:2"] {
        let post = http.post(format!("{base}/socket.io/?EIO=3&transport=polling&sid=x"));
        let answer = post.body(body).send().await.unwrap();
        assert_eq!(answer.status(), 200, "{body}");
    }
}
