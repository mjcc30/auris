use super::*;
use crate::queue_store::SavedQueue;

fn saved() -> SavedQueue {
    SavedQueue {
        tracks: (0..10)
            .map(|i| auris_core::Track::new(format!("src://nas/{i:02}.flac"), "nas".into()))
            .collect(),
        index: Some(4),
        position_secs: 90.0,
        shuffle: true,
        repeat: RepeatMode::All,
        shuffle_order: None,
    }
}

fn restored(saved: SavedQueue) -> Engine {
    let mut e = super::super::tests::preload_test_engine("src://local/next.wav");
    // a fresh start: nothing playing
    e.mixer = None;
    lock::write(&e.state).status = PlayStatus::Stopped;
    // same wiring as PlayerEngine::restore_queue (#837, #838)
    let order = saved.apply_to(&mut lock::write(&e.state));
    *lock::write(&e.shuffle_order) = order;
    e
}

/// Engine with an n-track queue, shuffle on, track 0 current.
fn shuffle_engine(n: usize, repeat: RepeatMode) -> Engine {
    let e = super::super::tests::preload_test_engine("src://local/next.wav");
    {
        let mut st = lock::write(&e.state);
        st.queue = (0..n)
            .map(|i| auris_core::Track::new(format!("src://nas/{i:02}.flac"), "nas".into()))
            .collect();
        st.queue_index = Some(0);
        st.shuffle = true;
        st.repeat = repeat;
        st.status = PlayStatus::Playing;
        st.position_secs = 1.0;
    }
    e
}

#[test]
fn a_restored_queue_is_paused_on_its_track_and_position_837() {
    let e = restored(saved());
    let st = lock::read(&e.state).clone();
    assert_eq!(st.status, PlayStatus::Paused);
    assert_eq!(st.queue.len(), 10);
    assert_eq!(st.queue_index, Some(4));
    assert_eq!(
        st.current.as_ref().map(|t| t.uri.as_str()),
        Some("src://nas/04.flac")
    );
    assert_eq!(st.position_secs, 90.0);
    assert!(st.shuffle);
    assert_eq!(st.repeat, RepeatMode::All);
    // nothing opened: no sound before the user resumes
    assert!(e.worker.is_none());
}

#[test]
fn resuming_a_restored_queue_opens_the_track_at_its_position_837() {
    let mut e = restored(saved());
    e.resume();
    assert_eq!(lock::read(&e.state).status, PlayStatus::Playing);
    assert!(e.worker.is_some());
    assert_eq!(e.pending_uri.as_deref(), Some("src://nas/04.flac"));
    assert_eq!(e.seek_after_ready, Some(90.0));
    e.stop_playback();
}

#[test]
fn a_saved_index_past_the_queue_restores_it_stopped_837() {
    let e = restored(SavedQueue {
        index: Some(10),
        ..saved()
    });
    let st = lock::read(&e.state).clone();
    assert_eq!(st.status, PlayStatus::Stopped);
    assert_eq!(st.queue.len(), 10);
    assert_eq!(st.queue_index, None);
    assert!(st.current.is_none());
}

#[test]
fn shuffle_next_joue_chaque_piste_une_fois_puis_arrete_838() {
    let mut e = shuffle_engine(10, RepeatMode::Off);
    let mut played = vec![0];
    for _ in 0..9 {
        let i = e.next_index().unwrap();
        e.play_queue_index(i);
        played.push(i);
    }
    let mut sorted = played.clone();
    sorted.sort();
    assert_eq!(sorted, (0..10).collect::<Vec<_>>());
    // end of the cycle, repeat off: stop
    assert_eq!(e.next_index(), None);
    e.stop_playback();
}

#[test]
fn shuffle_repeat_all_recommence_sans_la_derniere_838() {
    let mut e = shuffle_engine(6, RepeatMode::All);
    let mut played = vec![0];
    for _ in 0..5 {
        let i = e.next_index().unwrap();
        e.play_queue_index(i);
        played.push(i);
    }
    let last = *played.last().unwrap();
    let first = e.next_index().unwrap();
    assert_ne!(first, last);
    e.stop_playback();
}

#[test]
fn shuffle_prev_recule_dans_le_cycle_838() {
    let mut e = shuffle_engine(5, RepeatMode::Off);
    let a = e.next_index().unwrap();
    e.play_queue_index(a);
    let b = e.next_index().unwrap();
    e.play_queue_index(b);
    // position <= 3 s: previous step of the cycle
    assert_eq!(e.prev_index(), Some(a));
    assert_eq!(e.prev_index(), Some(0));
    // position > 3 s: restart the current track (unchanged behavior)
    lock::write(&e.state).position_secs = 10.0;
    assert_eq!(e.prev_index(), Some(b));
    e.stop_playback();
}

#[test]
fn shuffle_peek_ne_bouge_pas_le_cycle_838() {
    let mut e = shuffle_engine(5, RepeatMode::Off);
    let peeked = e.peek_next_index();
    // the real next returns the same track
    assert_eq!(e.next_index(), peeked);
    e.stop_playback();
}

/// Sequential mode with auto-skip AI on (#122): the preload peek must
/// target the next non-AI track, exactly like `next_index` does —
/// otherwise the preload (and a crossfade promotion) would land on an
/// AI-flagged track the engine would never play (#838 iter 2).
#[test]
fn peek_sequentiel_respecte_skip_ai_838() {
    let mut e = super::super::tests::preload_test_engine("src://local/next.wav");
    {
        let mut st = lock::write(&e.state);
        let mut b = auris_core::Track::new("src://nas/b.flac".into(), "nas".into());
        b.ai_flag = Some(true);
        st.queue = vec![
            auris_core::Track::new("src://nas/a.flac".into(), "nas".into()),
            b,
            auris_core::Track::new("src://nas/c.flac".into(), "nas".into()),
        ]
        .into();
        st.queue_index = Some(0);
        st.shuffle = false;
        st.repeat = RepeatMode::Off;
        st.status = PlayStatus::Playing;
    }
    e.playback.skip_ai = true;
    // the peek skips the AI-flagged B and targets C, like the real next
    assert_eq!(e.peek_next_index(), Some(2));
    assert_eq!(e.next_index(), Some(2));
    e.stop_playback();
}

#[test]
fn suppression_en_cours_ajuste_le_cycle_838() {
    let mut e = shuffle_engine(6, RepeatMode::Off);
    let mut played = vec![0usize];
    for _ in 0..2 {
        let i = e.next_index().unwrap();
        e.play_queue_index(i);
        played.push(i);
    }
    // remove an unheard track through the real command path
    let unheard = (0..6).find(|&j| !played.contains(&j)).unwrap();
    e.handle_command(super::super::Command::RemoveQueueItems(
        unheard..unheard + 1,
    ));
    // finishing the cycle: no heard track replayed, each remaining once
    let remap = |j: usize| if j > unheard { j - 1 } else { j };
    let mut rest = vec![];
    while let Some(i) = e.next_index() {
        e.play_queue_index(i);
        rest.push(i);
    }
    for h in played.iter().map(|&j| remap(j)) {
        assert!(!rest.contains(&h), "replayed heard track {h}");
    }
    let mut all: Vec<usize> = played.iter().map(|&j| remap(j)).collect();
    all.extend(rest);
    all.sort();
    let expected: Vec<usize> = (0..6)
        .filter(|&j| j != unheard)
        .map(|j| if j > unheard { j - 1 } else { j })
        .collect();
    assert_eq!(all, expected);
    e.stop_playback();
}

#[test]
fn une_file_restauree_reprend_son_cycle_aleatoire_838() {
    // saved mid-cycle: track 4 playing, tracks 1, 2, 3 already heard
    let mut s = saved();
    s.repeat = RepeatMode::Off;
    s.shuffle_order = Some((vec![1, 2, 3, 4, 0, 5, 6, 7, 8, 9], 3));
    let mut e = restored(s);
    // next picks the track after 4 in the saved cycle
    assert_eq!(e.next_index(), Some(0));
    // the heard tracks are not replayed before the cycle ends
    let mut rest = vec![];
    while let Some(i) = e.next_index() {
        rest.push(i);
    }
    assert!(!rest.contains(&1) && !rest.contains(&2) && !rest.contains(&3));
    // played: the current track 4 + the unheard tracks of the cycle
    let mut all = vec![4, 0];
    all.extend(rest);
    all.sort();
    assert_eq!(all, vec![0, 4, 5, 6, 7, 8, 9]);
    e.stop_playback();
}
