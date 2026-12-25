//! Engine worker tests (ready gate, preroll, ring push).

use super::*;
use std::sync::atomic::{AtomicBool, AtomicU8, AtomicU64};
use std::sync::{Arc, Mutex, RwLock, mpsc};
use std::time::Instant;

use ringbuf::traits::{Observer, Producer};

use auris_core::{
    CamillaSettings, CamillaStatus, PlayStatus, PlaybackSettings, PlayerState, Track,
};
use auris_sources::SourcesManager;
use tokio::sync::broadcast;

use crate::decoder::Chunk;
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
        exclusive: Arc::new(AtomicBool::new(false)),
        browser_tx,
        browser_spec: Arc::new(RwLock::new(None)),
        eq: Arc::new(RwLock::new(EqConfig::default())),
        karaoke: Arc::new(RwLock::new(KaraokeCfg::default())),
        worker: None,
        mixer: Some(mixer),
        pending_eot: false,
        pending_next: None,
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
fn ready_waits_until_archive_preroll_or_track_end() {
    let target = CHUNK_FRAMES * 2;
    assert!(!preroll_satisfied(target - 1, target, false));
    assert!(preroll_satisfied(target, target, false));
    assert!(preroll_satisfied(CHUNK_FRAMES, target, true));
}

#[test]
fn preroll_buffers_two_seconds_of_played_archive_streams_only() {
    assert_eq!(preroll_frames(false, true, 44_100), 88_200);
    assert_eq!(
        preroll_frames(true, true, 44_100),
        0,
        "prefetch never waits"
    );
    assert_eq!(
        preroll_frames(false, false, 44_100),
        0,
        "non-Archive source"
    );
    assert_eq!(preroll_frames(true, false, 44_100), 0);
    assert_eq!(preroll_frames(false, true, 768_000), 1_536_000);
}

fn ready_gate(tx: &mpsc::Sender<WorkerMsg>, preroll_frames: usize) -> ReadyGate {
    let (_prod, cons) = make_ring(2);
    ReadyGate {
        msg_tx: tx.clone(),
        spec: OutputSpec {
            rate: 48_000,
            channels: 2,
            bits: 24,
            is_dsd_dop: false,
        },
        duration: Some(12.5),
        preroll_frames,
        pending: Some((Box::default(), cons)),
    }
}

#[test]
fn ready_gate_without_preroll_sends_ready_immediately_and_once() {
    let (tx, rx) = mpsc::channel();
    let mut gate = ready_gate(&tx, 0);

    assert!(gate.poll(0, false));
    match rx.try_recv() {
        Ok(WorkerMsg::Ready { spec, duration, .. }) => {
            assert_eq!(spec.rate, 48_000);
            assert_eq!(duration, Some(12.5));
        }
        _ => panic!("Ready expected"),
    }
    assert!(gate.poll(10, true));
    assert!(rx.try_recv().is_err(), "Ready is sent only once");
}

#[test]
fn ready_gate_waits_for_the_preroll_or_the_end_of_the_track() {
    let (tx, rx) = mpsc::channel();
    let mut gate = ready_gate(&tx, 1_000);
    assert!(gate.poll(999, false));
    assert!(rx.try_recv().is_err(), "pre-roll not reached yet");
    assert!(gate.poll(1_000, false));
    assert!(matches!(rx.try_recv(), Ok(WorkerMsg::Ready { .. })));

    let mut short_track = ready_gate(&tx, 1_000);
    assert!(short_track.poll(10, true));
    assert!(matches!(rx.try_recv(), Ok(WorkerMsg::Ready { .. })));
}

/// Writes a short 16-bit mono PCM WAV (0.5 s at 8 kHz).
fn write_short_wav(path: &std::path::Path) {
    let rate = 8_000u32;
    let frames = rate / 2;
    let data_len = frames * 2;
    let mut w = Vec::new();
    w.extend_from_slice(b"RIFF");
    w.extend_from_slice(&(36 + data_len).to_le_bytes());
    w.extend_from_slice(b"WAVEfmt ");
    w.extend_from_slice(&16u32.to_le_bytes());
    w.extend_from_slice(&1u16.to_le_bytes()); // PCM
    w.extend_from_slice(&1u16.to_le_bytes()); // mono
    w.extend_from_slice(&rate.to_le_bytes());
    w.extend_from_slice(&(rate * 2).to_le_bytes()); // byte rate
    w.extend_from_slice(&2u16.to_le_bytes()); // block align
    w.extend_from_slice(&16u16.to_le_bytes()); // bits
    w.extend_from_slice(b"data");
    w.extend_from_slice(&data_len.to_le_bytes());
    for i in 0..frames {
        w.extend_from_slice(&((i % 200) as i16 * 100).to_le_bytes());
    }
    std::fs::write(path, w).unwrap();
}

#[test]
fn worker_announces_ready_then_decodes_a_local_track_to_the_end() {
    use ringbuf::traits::Consumer;

    let dir = std::env::temp_dir().join(format!("auris-worker-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    write_short_wav(&dir.join("a.wav"));
    let source = auris_core::Source::new_local("local", dir.to_str().unwrap());
    let uri = format!("src://{}/a.wav", source.id);
    let sources = Arc::new(SourcesManager::new(vec![source]).unwrap());

    let WorkerHandle {
        msg_rx,
        cmd_tx,
        join,
        ..
    } = spawn_worker(sources, uri, 0, false, false);
    let mut cons = match msg_rx.recv_timeout(Duration::from_secs(10)) {
        Ok(WorkerMsg::Ready { spec, cons, .. }) => {
            assert_eq!(spec.rate, 8_000);
            cons
        }
        Ok(WorkerMsg::Error(e)) => panic!("worker error: {e}"),
        _ => panic!("Ready expected first"),
    };

    // Play the role of the audio callback: drain the ring until EndOfTrack.
    let deadline = std::time::Instant::now() + Duration::from_secs(10);
    loop {
        while cons.try_pop().is_some() {}
        match msg_rx.recv_timeout(Duration::from_millis(10)) {
            Ok(WorkerMsg::EndOfTrack) => break,
            Ok(WorkerMsg::Error(e)) => panic!("worker error: {e}"),
            Ok(_) => {}
            Err(mpsc::RecvTimeoutError::Timeout) => {
                assert!(
                    std::time::Instant::now() < deadline,
                    "EndOfTrack never came"
                );
            }
            Err(mpsc::RecvTimeoutError::Disconnected) => {
                panic!("worker stopped before EndOfTrack")
            }
        }
    }
    drop(cmd_tx);
    join.unwrap().join().unwrap();
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn ready_gate_releases_when_the_ring_fills_before_the_preroll() {
    let (tx, rx) = mpsc::channel();
    let (mut prod, cons) = make_ring(2);
    let mut gate = ReadyGate {
        msg_tx: tx.clone(),
        spec: OutputSpec {
            rate: 44_100,
            channels: 1,
            bits: 16,
            is_dsd_dop: false,
        },
        duration: None,
        preroll_frames: 1_000,
        pending: Some((Box::default(), cons)),
    };
    // Packet-sized chunks (10 frames): the ring is full long before the pre-roll.
    let ten_frames = || Chunk {
        generation: 0,
        data: crate::decoder::ChunkData::F32(vec![0.0; 10]),
    };
    assert!(prod.try_push(ten_frames()).is_ok());
    assert!(gate.before_push(&prod));
    assert!(rx.try_recv().is_err(), "ring not full yet: keep buffering");
    assert!(prod.try_push(ten_frames()).is_ok());

    // The next push would block forever while the consumer is held back.
    assert!(gate.before_push(&prod));
    assert!(matches!(rx.try_recv(), Ok(WorkerMsg::Ready { .. })));
}

#[test]
fn ready_gate_reports_a_dropped_engine() {
    let (tx, rx) = mpsc::channel();
    drop(rx);
    assert!(!ready_gate(&tx, 0).poll(0, false));
    // Not due yet: nothing is sent, so the worker keeps decoding.
    assert!(ready_gate(&tx, 1_000).poll(0, false));
}

fn test_chunk() -> Chunk {
    Chunk {
        generation: 0,
        data: crate::decoder::ChunkData::F32(vec![0.0f32; 16]),
    }
}

#[test]
fn push_blocking_carries_cmd_when_ring_full_561() {
    let (mut prod, _cons) = make_ring(2);
    let mut n = 0;
    while prod.try_push(test_chunk()).is_ok() {
        n += 1;
    }
    assert!(n >= 1, "ring should hold at least one chunk");
    // a Seek arriving while blocked must be carried, not swallowed
    let (tx, rx) = mpsc::channel();
    tx.send(WorkerCmd::Seek(42.5, 1)).unwrap();
    let mut carried = None;
    assert!(push_blocking(&mut prod, test_chunk(), &rx, &mut carried));
    assert!(matches!(carried, Some(WorkerCmd::Seek(s, 1)) if (s - 42.5).abs() < 1e-9));
    // a Stop arriving while blocked stops the worker
    let (tx2, rx2) = mpsc::channel();
    tx2.send(WorkerCmd::Stop).unwrap();
    let mut carried2 = None;
    assert!(!push_blocking(&mut prod, test_chunk(), &rx2, &mut carried2));
    assert!(carried2.is_none());
}

#[test]
fn push_blocking_pushes_when_ring_not_full_561() {
    let (mut prod, _cons) = make_ring(4);
    let (_tx, rx) = mpsc::channel::<WorkerCmd>();
    let mut carried = None;
    assert!(push_blocking(&mut prod, test_chunk(), &rx, &mut carried));
    assert!(carried.is_none());
    assert_eq!(prod.occupied_len(), 1);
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
