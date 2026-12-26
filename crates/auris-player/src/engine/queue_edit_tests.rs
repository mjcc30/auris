use std::sync::Arc;

use auris_core::{PlayStatus, StopAfter};
use auris_sources::SourcesManager;

use super::super::tests::preload_test_engine;
use super::*;
use crate::shuffle::ShuffleOrder;

fn tracks(n: usize) -> Vec<Track> {
    (0..n)
        .map(|i| Track::new(format!("src://nas/{i}.flac"), "nas".into()))
        .collect()
}

/// Engine on track `current` of `n`, with a shuffle cycle drawn.
fn engine(n: usize, current: usize) -> Engine {
    let mut e = preload_test_engine("src://local/next.wav");
    {
        let mut st = lock::write(&e.state);
        st.queue = tracks(n).into();
        st.queue_index = Some(current);
    }
    *lock::write(&e.shuffle_order) = Some(ShuffleOrder::new(n, Some(current), &mut e.rng));
    e
}

/// Names of the tracks, and the one that plays. The cycle must still hold every
/// place once, its cursor on the current track.
fn shown(e: &Engine) -> (String, Option<String>) {
    let st = lock::read(&e.state);
    let name = |t: &Track| t.title.trim_end_matches(".flac").to_string();
    let (mut order, cursor) = lock::read(&e.shuffle_order).as_ref().unwrap().parts();
    if let Some(i) = st.queue_index {
        assert_eq!(order[cursor], i, "cursor of the cycle");
    }
    order.sort();
    assert_eq!(order, (0..st.queue.len()).collect::<Vec<_>>());
    (
        st.queue.iter().map(name).collect(),
        st.queue_index.and_then(|i| st.queue.get(i)).map(name),
    )
}

#[test]
fn the_current_track_is_followed_through_every_edit_1096() {
    let at = |s: &str| Some(s.to_string());
    let moves = [
        (0..2, 3, "234015"),
        (3..5, 0, "340125"),
        (2..3, 2, "012345"),
        (4..6, 4, "012345"),
        (0..6, 0, "012345"),
    ];
    for (range, to, want) in moves {
        let mut e = engine(6, 3);
        e.reorder_queue(Reorder::Move { range, to });
        assert_eq!(shown(&e), (want.into(), at("3")));
    }
    let mut e = engine(6, 3);
    e.reorder_queue(Reorder::Swap(3, 0));
    assert_eq!(shown(&e), ("312045".into(), at("3")));
    e.remove_queue_items(1..3);
    assert_eq!(shown(&e), ("3045".into(), at("3")));
    e.remove_queue_items(2..99);
    assert_eq!(shown(&e), ("30".into(), at("3")));
    e.remove_queue_items(0..1);
    assert_eq!(shown(&e), ("0".into(), None));
    e.remove_queue_items(7..9);
    assert_eq!(shown(&e), ("0".into(), None));
}

#[test]
fn a_place_out_of_the_queue_changes_nothing_1096() {
    let mut e = engine(3, 1);
    let rev = lock::read(&e.state).queue.rev();
    for how in [
        Reorder::Move { range: 0..1, to: 3 },
        Reorder::Move { range: 2..4, to: 0 },
        Reorder::Swap(0, 3),
        Reorder::Shuffle(1..4),
    ] {
        e.reorder_queue(how.clone());
        assert_eq!(lock::read(&e.state).queue.rev(), rev, "{how:?}");
    }
}

#[test]
fn a_mix_keeps_the_rest_in_place_and_starts_with_what_plays_1096() {
    let mut e = engine(40, 25);
    e.reorder_queue(Reorder::Shuffle(10..40));
    let st = lock::read(&e.state).clone();
    assert_eq!(st.queue_index, Some(10));
    assert_eq!(st.queue[10].uri, "src://nas/25.flac");
    let place = |t: &Track| t.title.trim_end_matches(".flac").parse::<usize>().unwrap();
    let places: Vec<usize> = st.queue.iter().map(place).collect();
    assert_eq!(places[..10], (0..10).collect::<Vec<_>>());
    assert!(!places[11..].is_sorted(), "not mixed: {places:?}");
    let mut sorted = places;
    sorted.sort();
    assert_eq!(sorted, (0..40).collect::<Vec<_>>());
}

#[test]
fn single_stops_after_the_track_and_oneshot_only_once_1096() {
    for (mode, after) in [
        (StopAfter::Once, StopAfter::No),
        (StopAfter::Always, StopAfter::Always),
    ] {
        let mut e = engine(3, 0);
        lock::write(&e.state).stop_after = mode;
        assert!(e.peek_following().is_none(), "nothing may be opened ahead");
        e.advance_after_eot();
        let st = lock::read(&e.state).clone();
        assert_eq!((st.status, st.stop_after), (PlayStatus::Stopped, after));
        assert!(e.worker.is_none());
    }
    // repeating one track is stronger: it plays on
    let mut e = engine(3, 0);
    {
        let mut st = lock::write(&e.state);
        st.current = Some(st.queue[0].clone());
        st.stop_after = StopAfter::Always;
        st.repeat = RepeatMode::One;
    }
    e.advance_after_eot();
    assert!(e.worker.is_some());
    e.stop_playback();
}

fn started() -> Arc<PlayerEngine> {
    PlayerEngine::start(
        Arc::new(SourcesManager::new(vec![]).unwrap()),
        None,
        0,
        false,
    )
}

#[tokio::test]
async fn a_command_is_done_once_settled_1096() {
    let e = started();
    for n in 1..50 {
        e.enqueue_all(tracks(n));
        e.clear_queue();
        e.settled().await;
        // without the wait, the clear took these away
        let first = e.enqueue_at(0, tracks(2)).unwrap();
        e.settled().await;
        let q = e.state().queue;
        assert_eq!((q.len(), q.position_of(first)), (2, Some(0)));
        e.clear_queue();
    }
}

#[tokio::test]
async fn tracks_put_before_the_current_one_push_it_1096() {
    let e = started();
    {
        let mut st = lock::write(&e.state);
        st.queue = tracks(3).into();
        st.queue_index = Some(1);
    }
    e.enqueue_at(1, tracks(2));
    assert_eq!(e.state().queue_index, Some(3));
    e.enqueue_at(4, tracks(1));
    e.enqueue_at(99, tracks(1));
    let st = e.state();
    assert_eq!((st.queue_index, st.queue.len()), (Some(3), 7));
    assert_eq!(st.queue[3].uri, "src://nas/1.flac");
}

#[tokio::test]
async fn what_follows_is_what_the_modes_say_1096() {
    let e = started();
    assert_eq!(e.following_index(), None);
    {
        let mut st = lock::write(&e.state);
        st.queue = tracks(3).into();
        st.queue_index = Some(2);
    }
    let ask = |repeat, stop| {
        e.set_repeat_and_stop(repeat, stop);
        e.following_index()
    };
    assert_eq!(ask(RepeatMode::Off, StopAfter::No), None);
    assert_eq!(ask(RepeatMode::All, StopAfter::No), Some(0));
    assert_eq!(ask(RepeatMode::All, StopAfter::Once), None);
    assert_eq!(ask(RepeatMode::One, StopAfter::No), Some(2));
    e.set_repeat(RepeatMode::All);
    e.set_shuffle(true);
    assert_eq!(e.following_index(), None, "the cycle is not drawn yet");
    let order = ShuffleOrder::from_saved(vec![2, 1, 0], 0, Some(2), 3);
    *lock::write(&e.shuffle_order) = order;
    assert_eq!(e.following_index(), Some(1));
}
