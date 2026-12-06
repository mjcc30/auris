//! Regression test: `enqueue_next` must update `state().queue` synchronously
//! (like `enqueue`), otherwise HTTP handlers answering right after the call
//! race the engine thread and return a stale queue (flaky baseline in the
//! cargo-mutants CI legs).

use std::sync::Arc;

use auris_core::Track;
use auris_player::PlayerEngine;
use auris_sources::SourcesManager;

#[test]
fn enqueue_next_est_visible_dans_le_state_immediatement() {
    let sources = Arc::new(SourcesManager::new(vec![]).unwrap());
    let engine = PlayerEngine::start(sources, None, 80, false);

    engine.enqueue_next(vec![Track::new(
        "src://local1/a.wav".into(),
        "local1".into(),
    )]);

    let q = engine.state().queue;
    assert_eq!(
        q.len(),
        1,
        "enqueue_next doit mettre a jour la file de facon synchrone"
    );
    assert!(q[0].uri.ends_with("a.wav"));
}

#[test]
fn enqueue_next_insere_apres_la_piste_courante() {
    let sources = Arc::new(SourcesManager::new(vec![]).unwrap());
    let engine = PlayerEngine::start(sources, None, 80, false);

    engine.enqueue(Track::new("src://local1/c.wav".into(), "local1".into()));
    engine.enqueue_next(vec![Track::new(
        "src://local1/a.wav".into(),
        "local1".into(),
    )]);
    engine.enqueue(Track::new("src://local1/b.wav".into(), "local1".into()));

    let st = engine.state();
    let uris: Vec<&str> = st.queue.iter().map(|t| t.uri.as_str()).collect();
    assert_eq!(
        uris,
        vec![
            "src://local1/a.wav",
            "src://local1/c.wav",
            "src://local1/b.wav"
        ],
        "rien ne joue (queue_index = None) -> add-next s'insere en tete"
    );
}
