//! Engine worker tests (ready gate, preroll, ring push).

use super::*;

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

    let (msg_rx, cmd_tx, join) =
        spawn_worker(sources, uri, Arc::new(AtomicU64::new(0)), false, false);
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
    join.join().unwrap();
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
    tx.send(WorkerCmd::Seek(42.5)).unwrap();
    let mut carried = None;
    assert!(push_blocking(&mut prod, test_chunk(), &rx, &mut carried));
    assert!(matches!(carried, Some(WorkerCmd::Seek(s)) if (s - 42.5).abs() < 1e-9));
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
