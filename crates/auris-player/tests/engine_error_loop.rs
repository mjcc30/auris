//! #550: an unreadable track (e.g. an archive.org item removed upstream,
//! HTTP 503 on open) must not loop forever on `WorkerMsg::Error` when
//! repeat is on: `next_index()` returns the same index again and the UI
//! stayed stuck on "playing" at 0:00 with an error toast loop.

use std::sync::Arc;
use std::time::{Duration, Instant};

use auris_core::{PlayStatus, PlayerState, RepeatMode, Track};
use auris_player::PlayerEngine;
use auris_sources::SourcesManager;

/// Waits until `cond(state)` holds; fails after `secs`. Returns the last state.
fn wait_until(
    engine: &PlayerEngine,
    secs: u64,
    what: &str,
    cond: impl Fn(&PlayerState) -> bool,
) -> PlayerState {
    let deadline = Instant::now() + Duration::from_secs(secs);
    loop {
        let st = engine.state();
        if cond(&st) {
            return st;
        }
        assert!(
            Instant::now() < deadline,
            "{what}: condition jamais atteinte, status={:?} qidx={:?}",
            st.status,
            st.queue_index
        );
        std::thread::sleep(Duration::from_millis(50));
    }
}

#[test]
fn erreur_ouverture_ne_boucle_pas_avec_repeat_all_550() {
    let sources = Arc::new(SourcesManager::new(vec![]).unwrap());
    let engine = PlayerEngine::start(sources, None, 80, false);
    engine.set_repeat(RepeatMode::All);
    // no backend registered for "dead": open_uri fails immediately
    engine.enqueue(Track::new("src://dead/x.flac".into(), "dead".into()));
    engine.play_queue_index(0);

    // the track must first be attempted (status Playing)…
    wait_until(&engine, 5, "play never started", |st| {
        st.status == PlayStatus::Playing
    });
    // …then, without the fix, the error loop keeps it Playing forever
    // (repeat=all + single dead track -> next_index returns 0 again).
    let st = wait_until(&engine, 10, "boucle infinie d'erreurs", |st| {
        st.status == PlayStatus::Stopped
    });
    assert_eq!(st.position_secs, 0.0);
}

#[test]
fn erreur_ouverture_ne_boucle_pas_avec_repeat_one_550() {
    let sources = Arc::new(SourcesManager::new(vec![]).unwrap());
    let engine = PlayerEngine::start(sources, None, 80, false);
    engine.set_repeat(RepeatMode::One);
    engine.enqueue(Track::new("src://dead/y.flac".into(), "dead".into()));
    engine.play_queue_index(0);

    wait_until(&engine, 5, "play never started", |st| {
        st.status == PlayStatus::Playing
    });
    wait_until(&engine, 10, "repeat=one: boucle infinie d'erreurs", |st| {
        st.status == PlayStatus::Stopped
    });
}
