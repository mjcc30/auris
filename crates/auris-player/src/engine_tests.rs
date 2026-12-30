//! Engine tests (preload guard, missing DAC, stop of a worker, queue).

use super::*;
use std::sync::atomic::{AtomicBool, AtomicU8, AtomicU32, AtomicU64};
use std::sync::{Arc, Mutex, RwLock, mpsc};
use std::time::Instant;

use auris_core::{
    CamillaSettings, CamillaStatus, PlayStatus, PlaybackSettings, PlayerState, Track,
};
use auris_sources::SourcesManager;
use tokio::sync::broadcast;

use crate::device_watch::DeviceWatch;
use crate::eq::EqConfig;
use crate::karaoke::KaraokeCfg;
use crate::mixer::spawn_mixer;
use crate::output::make_ring;
use crate::stall::StallWatchdog;

/// Builds a minimal `Engine` for testing the preload guard (#796).
/// The returned engine has: gapless on, status Playing, a 2-track queue
/// (index 0 current), a mixer whose `frames_pushed` is past the preload
/// threshold, and a non-DoP `cur_spec`.
pub(super) fn preload_test_engine(next_uri: &str) -> Engine {
    let (_cmd_tx, cmd_rx) = mpsc::channel();
    let (events, _) = broadcast::channel::<WsEvent>(4);
    let (browser_tx, _) = broadcast::channel::<BrowserFrame>(4);
    let state = Arc::new(RwLock::new(PlayerState::default()));
    let generation = Arc::new(AtomicU64::new(0));
    let frames_out = Arc::new(AtomicU64::new(0));
    let cur_rate = Arc::new(AtomicU64::new(44_100));
    // Queue: index 0 = current, index 1 = next (the URI under test).
    {
        let mut st = lock::write(&state);
        st.status = PlayStatus::Playing;
        st.duration_secs = 10.0;
        st.queue = vec![
            Track::new("src://local/current.wav".into(), "current".into()),
            Track::new(next_uri.into(), "next".into()),
        ]
        .into();
        st.queue_index = Some(0);
    }
    // Mixer past the preload threshold: duration 10 s, gapless (xf=0),
    // threshold = total - rate = 10*44100 - 44100 = 396900 frames.
    let (mixer, _cons) = spawn_mixer(generation.clone(), 8, frames_out.clone());
    mixer.frames_pushed.store(500_000, Ordering::SeqCst);
    Engine {
        sources: Arc::new(SourcesManager::new(vec![]).unwrap()),
        cmd_rx,
        state,
        events,
        volume: Arc::new(AtomicU8::new(50)),
        max_volume: Arc::new(AtomicU8::new(100)),
        curve: Arc::new(AtomicU8::new(0)),
        vol_mode: Arc::new(AtomicU8::new(0)),
        muted: Arc::new(AtomicBool::new(false)),
        frames_out,
        generation,
        cur_rate,
        output: None,
        device_name: None,
        exclusive_recover_at: None,
        stall: StallWatchdog::new(Instant::now()),
        out_mode: Arc::new(AtomicU8::new(0)),
        outputs_asked: Arc::new(AtomicU32::new(0)),
        exclusive: Arc::new(AtomicBool::new(false)),
        browser_tx,
        browser_spec: Arc::new(RwLock::new(None)),
        eq: Arc::new(RwLock::new(EqConfig::default())),
        karaoke: Arc::new(RwLock::new(KaraokeCfg::default())),
        worker: None,
        mixer: Some(mixer),
        pending_eot: false,
        pending_next: None,
        fading: None,
        tempo: 1.0,
        seeks_pending: 0,
        cur_spec: Some(OutputSpec {
            rate: 44_100,
            channels: 2,
            bits: 16,
            is_dsd_dop: false,
        }),
        pending_uri: None,
        seek_after_ready: None,
        crossfade_ms: Arc::new(AtomicU64::new(0)),
        automix_on: Arc::new(AtomicBool::new(false)),
        automix_max_ms: Arc::new(AtomicU64::new(8_000)),
        bpm: Arc::new(Mutex::new(HashMap::new())),
        error_streak: Vec::new(),
        preload_dropped_uri: None,
        opened: false,
        pending_skip: None,
        prepare_next: None,
        prepare_done_uri: None,
        gapless: Arc::new(AtomicBool::new(true)),
        loudness_lookup: Arc::new(RwLock::new(None)),
        resolved_lookup: Arc::new(RwLock::new(None)),
        camilla: CamillaSettings::default(),
        camilla_status: Arc::new(RwLock::new(CamillaStatus::default())),
        dsp_external: Arc::new(AtomicBool::new(false)),
        home_device: None,
        device_watch: DeviceWatch::default(),
        dac_shared: Arc::new(AtomicBool::new(false)),
        home_is_back: false,
        playback: PlaybackSettings::default(),
        dsd_pcm_fallback: false,
        rng: shuffle::XorShift(0x853c49e6748fea9b),
        shuffle_order: Arc::new(RwLock::new(None)),
        late: Arc::default(),
    }
}

#[test]
fn preload_dropped_uri_blocks_retry_796() {
    let uri = "src://nas/album/track.dsf";
    let mut engine = preload_test_engine(uri);
    // Simulate: the preload of `uri` was dropped (incompatible format).
    engine.preload_dropped_uri = Some(uri.to_string());
    // maybe_preload must not spawn a new worker for the same URI.
    engine.maybe_preload();
    assert!(
        engine.pending_next.is_none(),
        "preload must not be retried for a dropped URI (#796)"
    );
    // A different URI must still be preloaded.
    engine.preload_dropped_uri = Some("src://nas/other.dsf".to_string());
    engine.maybe_preload();
    assert!(
        engine.pending_next.is_some(),
        "a different URI must still be preloaded"
    );
    if let Some(p) = engine.pending_next.take() {
        p.worker.stop();
    }
    if let Some(m) = engine.mixer.take() {
        m.stop();
    }
}

#[test]
fn start_track_clears_preload_dropped_uri_796() {
    let uri = "src://nas/album/track.dsf";
    let mut engine = preload_test_engine(uri);
    engine.preload_dropped_uri = Some(uri.to_string());
    engine.start_track("src://local/current.wav".into(), None);
    assert!(
        engine.preload_dropped_uri.is_none(),
        "start_track must clear the dropped-URI guard (#796)"
    );
    if let Some(m) = engine.mixer.take() {
        m.stop();
    }
    if let Some(w) = engine.worker.take() {
        w.stop();
    }
}

#[test]
fn stop_playback_clears_preload_dropped_uri_796() {
    let uri = "src://nas/album/track.dsf";
    let mut engine = preload_test_engine(uri);
    engine.preload_dropped_uri = Some(uri.to_string());
    engine.stop_playback();
    assert!(
        engine.preload_dropped_uri.is_none(),
        "stop_playback must clear the dropped-URI guard (#796)"
    );
}

/// Ready of B arriving while paused (same format): B is dropped because of
/// the status, not the format, so NO guard may be set — after resume,
/// maybe_preload must relaunch the worker and the gapless transition is
/// preserved (review of #796, iter 1).
#[test]
fn paused_ready_drop_keeps_preload_retry_796() {
    let uri = "src://local/next.wav";
    let mut engine = preload_test_engine(uri);
    // Preload of B in flight.
    engine.maybe_preload();
    assert!(engine.pending_next.is_some());
    // The user pauses while B is opening.
    lock::write(&engine.state).status = PlayStatus::Paused;
    // B's Ready arrives during the pause, same format as the current track.
    let (_prod, cons) = make_ring(2);
    engine.handle_pending_msg(WorkerMsg::Ready {
        spec: OutputSpec {
            rate: 44_100,
            channels: 2,
            bits: 16,
            is_dsd_dop: false,
        },
        meta: Box::default(),
        duration: Some(10.0),
        cons,
    });
    assert!(engine.pending_next.is_none());
    assert!(
        engine.preload_dropped_uri.is_none(),
        "a drop due to the pause must not set the guard (#796)"
    );
    // Resume: maybe_preload must relaunch the worker (gapless preserved).
    lock::write(&engine.state).status = PlayStatus::Playing;
    engine.maybe_preload();
    assert!(
        engine.pending_next.is_some(),
        "after resume the preload must be retried (#796)"
    );
    if let Some(p) = engine.pending_next.take() {
        p.worker.stop();
    }
    if let Some(m) = engine.mixer.take() {
        m.stop();
    }
}

/// Ready of B with a genuinely incompatible format while Playing: the guard
/// MUST be set, otherwise maybe_preload retries every tick (~200 ms) — the
/// loop of #796.
#[test]
fn incompatible_ready_sets_preload_guard_796() {
    let uri = "src://local/next96.wav";
    let mut engine = preload_test_engine(uri);
    engine.maybe_preload();
    assert!(engine.pending_next.is_some());
    // B's Ready arrives while Playing, 96 kHz vs current 44.1 kHz.
    let (_prod, cons) = make_ring(2);
    engine.handle_pending_msg(WorkerMsg::Ready {
        spec: OutputSpec {
            rate: 96_000,
            channels: 2,
            bits: 24,
            is_dsd_dop: false,
        },
        meta: Box::default(),
        duration: Some(10.0),
        cons,
    });
    assert!(engine.pending_next.is_none());
    assert_eq!(engine.preload_dropped_uri.as_deref(), Some(uri));
    // maybe_preload must not retry: no 200 ms loop (#796).
    engine.maybe_preload();
    assert!(
        engine.pending_next.is_none(),
        "an incompatible format must not be retried every tick (#796)"
    );
    if let Some(m) = engine.mixer.take() {
        m.stop();
    }
}

#[test]
fn a_chosen_dac_that_is_switched_off_is_reported() {
    let sources = Arc::new(SourcesManager::new(vec![]).unwrap());
    let engine = PlayerEngine::start(sources, Some("DAC switched off".into()), 50, false);
    let mut events = engine.events.subscribe();
    let deadline = std::time::Instant::now() + Duration::from_secs(10);
    while std::time::Instant::now() < deadline {
        match events.try_recv() {
            Ok(ev) if format!("{ev:?}").contains("DAC switched off") => return,
            Ok(_) => {}
            Err(_) => std::thread::sleep(Duration::from_millis(20)),
        }
    }
    panic!("nothing tells the user that the chosen DAC is missing");
}

/// #770: a worker blocked in a long I/O read (network stream, slow disk)
/// must not freeze the engine thread in `join()` indefinitely. `stop()`
/// sends `Stop` then waits at most `STOP_JOIN_TIMEOUT` before detaching.
#[test]
fn stop_detaches_a_worker_blocked_in_io_770() {
    let (_msg_tx, msg_rx) = mpsc::channel::<WorkerMsg>();
    let (cmd_tx, _cmd_rx) = mpsc::channel::<WorkerCmd>();
    // Simulate a worker blocked in a network read that never returns.
    let join = std::thread::spawn(|| {
        std::thread::sleep(Duration::from_secs(60));
    });
    let handle = WorkerHandle {
        msg_rx,
        cmd_tx,
        join: Some(join),
        ended: Arc::default(),
        opening: Arc::default(),
    };
    let start = std::time::Instant::now();
    handle.stop();
    let elapsed = start.elapsed();
    assert!(
        elapsed < Duration::from_secs(10),
        "stop() blocked for {elapsed:?} on a stuck worker — the engine thread would freeze (#770)"
    );
}

/// #770: a worker that exits promptly on `Stop` is still joined cleanly
/// (no detach, no leaked thread) — the bounded wait must not regress the
/// normal path.
#[test]
fn stop_joins_a_responsive_worker_770() {
    let (_msg_tx, msg_rx) = mpsc::channel::<WorkerMsg>();
    let (cmd_tx, cmd_rx) = mpsc::channel::<WorkerCmd>();
    let join = std::thread::spawn(move || {
        // Behave like the real worker: exit as soon as Stop arrives.
        loop {
            match cmd_rx.try_recv() {
                Ok(WorkerCmd::Stop) | Err(mpsc::TryRecvError::Disconnected) => return,
                _ => std::thread::sleep(Duration::from_millis(5)),
            }
        }
    });
    let handle = WorkerHandle {
        msg_rx,
        cmd_tx,
        join: Some(join),
        ended: Arc::default(),
        opening: Arc::default(),
    };
    let start = std::time::Instant::now();
    handle.stop();
    let elapsed = start.elapsed();
    assert!(
        elapsed < Duration::from_secs(2),
        "a responsive worker must be joined quickly, took {elapsed:?}"
    );
}

/// #770: selecting a new track (PlayQueue -> play_queue_index) must update
/// `st.current` immediately — the UI must not stay frozen on the previous
/// track until `Ready` arrives (which may never come if the opening blocks).
#[test]
fn play_queue_index_shows_requested_track_before_ready_770() {
    let mut engine = preload_test_engine("src://local/next.wav");
    // Queue: index 0 = current (playing), index 1 = the radio the user selects.
    // Local nonexistent URI: the spawned worker fails its open instantly,
    // no network is attempted (hermetic test).
    let mut radio = Track::new("src://local/radio.mp3".into(), "local".into());
    radio.title = "RTL".into();
    let mut current = Track::new("src://local/current.wav".into(), "local".into());
    current.title = "Joni Mitchell - Blue".into();
    {
        let mut st = lock::write(&engine.state);
        st.queue = vec![current.clone(), radio.clone()].into();
        st.queue_index = Some(0);
        st.current = Some(current);
        st.status = PlayStatus::Playing;
        st.position_secs = 42.0;
    }
    // The user selects the radio (index 1).
    engine.play_queue_index(1);
    let st = lock::read(&engine.state);
    assert_eq!(
        st.current.as_ref().map(|t| t.title.as_str()),
        Some("RTL"),
        "st.current must show the requested track immediately, not the previous one (#770)"
    );
    assert_eq!(st.queue_index, Some(1));
    assert_eq!(
        st.position_secs, 0.0,
        "position must reset on track change (#770)"
    );
    drop(st);
    if let Some(w) = engine.worker.take() {
        w.stop();
    }
    if let Some(m) = engine.mixer.take() {
        m.stop();
    }
}

/// #838 iter 3 regression: the shuffle order must stay a permutation of
/// `0..queue.len()` when the engine thread removes a track while an HTTP
/// thread enqueues one. Before the fix, each mutation took the state lock
/// then released it before taking the shuffle_order lock — an interleaved
/// remove/enqueue corrupted the permutation (duplicate + missing index:
/// a track replayed and one never played). After the fix, every queue+order
/// mutation is atomic under the state lock (ordering: state → shuffle_order).
#[test]
fn shuffle_order_reste_une_permutation_sous_remove_enqueue_concurrents_838() {
    let sources = Arc::new(SourcesManager::new(vec![]).unwrap());
    let engine = PlayerEngine::start(sources, None, 80, false);

    // Set up: 8 tracks, shuffle on, track 0 current, cycle order created.
    {
        let mut st = lock::write(&engine.state);
        st.queue = (0..8)
            .map(|i| Track::new(format!("src://nas/{i:02}.flac"), "nas".into()))
            .collect();
        st.queue_index = Some(0);
        st.shuffle = true;
        st.status = PlayStatus::Playing;
        let mut rng = shuffle::XorShift(0x838);
        *lock::write(&engine.shuffle_order) = Some(shuffle::ShuffleOrder::new(
            st.queue.len(),
            st.queue_index,
            &mut rng,
        ));
    }

    let stop = Arc::new(AtomicBool::new(false));

    // Thread A — HTTP path: real `PlayerEngine::enqueue` (synchronous
    // state+order update, then a publish-only command).
    let engine_a = engine.clone();
    let stop_a = stop.clone();
    let handle_a = std::thread::spawn(move || {
        let mut i = 0;
        while !stop_a.load(Ordering::Relaxed) {
            engine_a.enqueue(Track::new(
                format!("src://nas/extra{i:03}.flac"),
                "nas".into(),
            ));
            i += 1;
            if i > 200 {
                break;
            }
        }
    });

    // Thread B — engine path: real `remove_queue_item` commands, processed
    // by the engine thread through `handle_command`.
    let engine_b = engine.clone();
    let stop_b = stop.clone();
    let handle_b = std::thread::spawn(move || {
        while !stop_b.load(Ordering::Relaxed) {
            let len = engine_b.state().queue.len();
            if len > 2 {
                engine_b.remove_queue_item(len / 2);
            }
            std::thread::yield_now();
        }
    });

    // Main thread: check the invariant while holding BOTH read locks —
    // writers hold both write locks inside one critical section (the fix),
    // so the snapshot is always consistent.
    for _ in 0..500 {
        {
            let st = lock::read(&engine.state);
            let order = lock::read(&engine.shuffle_order);
            if let Some(o) = order.as_ref() {
                let (perm, _) = o.parts();
                let n = st.queue.len();
                assert_eq!(
                    perm.len(),
                    n,
                    "order len {} != queue len {} — permutation broken",
                    perm.len(),
                    n
                );
                let mut sorted = perm.clone();
                sorted.sort();
                let expected: Vec<usize> = (0..n).collect();
                assert_eq!(
                    sorted, expected,
                    "order {sorted:?} is not a permutation of 0..{n}"
                );
            }
        }
        std::thread::yield_now();
    }

    stop.store(true, Ordering::Relaxed);
    handle_a.join().unwrap();
    handle_b.join().unwrap();
    // Let the engine thread drain the remaining commands.
    std::thread::sleep(Duration::from_millis(300));

    // Final definitive check after all mutations settled.
    {
        let st = lock::read(&engine.state);
        let order = lock::read(&engine.shuffle_order);
        if let Some(o) = order.as_ref() {
            let (perm, _) = o.parts();
            let n = st.queue.len();
            assert_eq!(perm.len(), n, "final: order len != queue len");
            let mut sorted = perm.clone();
            sorted.sort();
            let expected: Vec<usize> = (0..n).collect();
            assert_eq!(sorted, expected, "final: order is not a permutation");
        }
    }
}
