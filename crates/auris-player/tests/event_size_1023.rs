//! An event waiting in the channel must not own the queue (#1023): a client
//! that stops reading keeps up to 256 of them.

use std::sync::Arc;
use std::time::Duration;

use auris_core::Track;
use auris_player::PlayerEngine;
use auris_sources::SourcesManager;

#[test]
fn an_event_stays_small_whatever_the_length_of_the_queue_1023() {
    let sources = Arc::new(SourcesManager::new(vec![]).unwrap());
    let engine = PlayerEngine::start(sources, None, 80, false);
    let mut events = engine.events.subscribe();
    let track = |i| Track::new(format!("src://gen/{i}.flac"), "gen".into());
    engine.enqueue_next((0..2000).map(track).collect());
    engine.enqueue(track(2000));
    engine.set_volume(40);
    engine.move_queue_item(0, 5);
    engine.remove_queue_item(3);
    std::thread::sleep(Duration::from_millis(500));

    let sizes: Vec<usize> = std::iter::from_fn(|| events.try_recv().ok())
        .map(|ev| format!("{ev:?}").len())
        .collect();
    // two additions, a volume, then a queue and a state for each edit
    assert_eq!(sizes.len(), 7);
    assert!(sizes.iter().all(|&n| n < 4096), "{sizes:?}");
}
