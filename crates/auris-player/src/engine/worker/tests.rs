//! Commands that reach a worker holding its chunks for automix (#1074).

use std::sync::{Arc, mpsc};
use std::time::Duration;

use auris_sources::SourcesManager;
use ringbuf::traits::{Consumer, Observer, Producer};

use super::*;
use crate::decoder::ChunkData;

fn chunk() -> Chunk {
    Chunk {
        generation: 0,
        data: ChunkData::F32(vec![0.0; 16]),
    }
}

#[test]
fn a_jump_asked_while_waiting_for_the_tempo_is_handed_back_1074() {
    let (tx, rx) = mpsc::channel();
    tx.send(WorkerCmd::Seek(2.0, 3)).unwrap();
    let mut carried = None;
    let ratio = wait_tempo_ratio(&rx, Duration::from_secs(60), &mut carried);
    assert_eq!(ratio, Ok(None));
    assert!(matches!(carried, Some(WorkerCmd::Seek(at, 3)) if at == 2.0));

    // what is held comes before the jump: none of it goes out, and no other
    // command is read over the one that waits
    tx.send(WorkerCmd::Seek(4.0, 4)).unwrap();
    let (mut prod, _cons) = make_ring(1);
    let mut ready = ReadyGate {
        msg_tx: mpsc::channel().0,
        spec: OutputSpec {
            rate: 44_100,
            channels: 2,
            bits: 16,
            is_dsd_dop: false,
        },
        duration: None,
        preroll_frames: 0,
        pending: None,
    };
    let mut hold = vec![chunk(), chunk()];
    assert!(flush_hold(
        &mut hold,
        &mut None,
        &mut prod,
        &rx,
        3,
        &mut carried,
        &mut ready,
    ));
    assert!(prod.is_empty());
    assert!(matches!(carried, Some(WorkerCmd::Seek(_, 3))));
}

#[test]
fn a_late_tempo_ratio_drops_no_sound_1074() {
    let (mut prod, mut cons) = make_ring(1);
    assert!(prod.try_push(chunk()).is_ok());
    let (tx, rx) = mpsc::channel();
    tx.send(WorkerCmd::SetTempoRatio(1.0)).unwrap();
    let reader = std::thread::spawn(move || {
        std::thread::sleep(Duration::from_millis(30));
        cons.try_pop();
        cons
    });
    let mut carried = None;
    assert!(push_blocking(&mut prod, chunk(), &rx, &mut carried));
    let cons = reader.join().unwrap();
    assert!(carried.is_none());
    assert_eq!(cons.occupied_len(), 1, "the chunk that waited is in");
}

/// 16-bit mono WAV at 8 kHz whose samples are their own position.
fn write_ramp(path: &std::path::Path, frames: i16) {
    let data_len = frames as u32 * 2;
    let mut v = Vec::new();
    v.extend_from_slice(b"RIFF");
    v.extend_from_slice(&(36 + data_len).to_le_bytes());
    v.extend_from_slice(b"WAVEfmt ");
    v.extend_from_slice(&16u32.to_le_bytes());
    v.extend_from_slice(&1u16.to_le_bytes()); // PCM
    v.extend_from_slice(&1u16.to_le_bytes());
    v.extend_from_slice(&8_000u32.to_le_bytes());
    v.extend_from_slice(&16_000u32.to_le_bytes());
    v.extend_from_slice(&2u16.to_le_bytes());
    v.extend_from_slice(&16u16.to_le_bytes());
    v.extend_from_slice(b"data");
    v.extend_from_slice(&data_len.to_le_bytes());
    for i in 0..frames {
        v.extend_from_slice(&i.to_le_bytes());
    }
    std::fs::write(path, v).unwrap();
}

/// Stereo 16-bit WAV at 8 kHz: a positive level up to `turn`, negative after.
fn write_two_levels(path: &std::path::Path, turn: u32, frames: u32) {
    let data_len = frames * 4;
    let mut v = Vec::new();
    v.extend_from_slice(b"RIFF");
    v.extend_from_slice(&(36 + data_len).to_le_bytes());
    v.extend_from_slice(b"WAVEfmt ");
    v.extend_from_slice(&16u32.to_le_bytes());
    v.extend_from_slice(&1u16.to_le_bytes()); // PCM
    v.extend_from_slice(&2u16.to_le_bytes());
    v.extend_from_slice(&8_000u32.to_le_bytes());
    v.extend_from_slice(&32_000u32.to_le_bytes());
    v.extend_from_slice(&4u16.to_le_bytes());
    v.extend_from_slice(&16u16.to_le_bytes());
    v.extend_from_slice(b"data");
    v.extend_from_slice(&data_len.to_le_bytes());
    for i in 0..frames {
        let level: i16 = if i < turn { 16_384 } else { -16_384 };
        v.extend_from_slice(&level.to_le_bytes());
        v.extend_from_slice(&level.to_le_bytes());
    }
    std::fs::write(path, v).unwrap();
}

#[test]
fn a_jump_drops_what_the_stretcher_held_and_keeps_the_tempo_1080() {
    let dir = std::env::temp_dir().join(format!("auris-stretch-1080-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    // 30 s; the level turns at 22 s, past what automix analyses
    write_two_levels(&dir.join("a.wav"), 176_000, 240_000);
    let source = auris_core::Source::new_local("local", dir.to_str().unwrap());
    let uri = format!("src://{}/a.wav", source.id);
    let sources = Arc::new(SourcesManager::new(vec![source]).unwrap());

    let worker = spawn_worker(sources, uri, 0, true, false);
    worker.cmd_tx.send(WorkerCmd::SetAutomix).unwrap();
    let next = || worker.msg_rx.recv_timeout(Duration::from_secs(20));
    let mut cons = None;
    loop {
        match next().expect("no BPM") {
            WorkerMsg::Ready { cons: c, .. } => cons = Some(c),
            WorkerMsg::Bpm(_) => break,
            _ => {}
        }
    }
    worker.cmd_tx.send(WorkerCmd::SetTempoRatio(1.05)).unwrap();
    let mut cons = cons.expect("no ring");
    let deadline = std::time::Instant::now() + Duration::from_secs(20);
    // a full ring: the stretcher holds sound from before the jump
    while !cons.is_full() {
        assert!(std::time::Instant::now() < deadline, "ring never filled");
        std::thread::sleep(Duration::from_millis(5));
    }
    worker.cmd_tx.send(WorkerCmd::Seek(25.0, 1)).unwrap();
    let mut frames = 0;
    loop {
        // read first: the end is only told once the ring is empty
        let msg = worker.msg_rx.try_recv();
        while let Some(c) = cons.try_pop() {
            if c.generation != 1 {
                continue;
            }
            let ChunkData::F32(v) = c.data else {
                panic!("PCM expected")
            };
            assert_eq!(v.len() % 2, 0, "half a frame");
            let old = v.iter().position(|&s| s > 0.0);
            assert_eq!(old, None, "sound from before the jump, {frames} frames in");
            frames += v.len() / 2;
        }
        if matches!(msg, Ok(WorkerMsg::EndOfTrack)) {
            break;
        }
        assert!(std::time::Instant::now() < deadline, "no end");
        std::thread::sleep(Duration::from_millis(5));
    }
    // 5 s are left, plus at most the packet the jump landed in, all at 1.05
    assert!((42_000..=43_210).contains(&frames), "{frames} frames");
    worker.stop();
    let _ = std::fs::remove_dir_all(dir);
}

/// The jump comes while the held pieces are sent: the ring is full, and nobody
/// reads it before the decoder took the jump. The piece decoded just before
/// went into the emptied stretcher, then came out with the sound after it.
#[test]
fn a_jump_while_the_held_pieces_are_sent_drops_the_last_one_1117() {
    let dir = std::env::temp_dir().join(format!("auris-stretch-1117-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    write_two_levels(&dir.join("a.wav"), 176_000, 240_000);
    let source = auris_core::Source::new_local("local", dir.to_str().unwrap());
    let uri = format!("src://{}/a.wav", source.id);
    let sources = Arc::new(SourcesManager::new(vec![source]).unwrap());

    let worker = spawn_worker(sources, uri, 0, true, false);
    worker.cmd_tx.send(WorkerCmd::SetAutomix).unwrap();
    let next = || worker.msg_rx.recv_timeout(Duration::from_secs(20));
    let mut cons = None;
    loop {
        match next().expect("no BPM") {
            WorkerMsg::Ready { cons: c, .. } => cons = Some(c),
            WorkerMsg::Bpm(_) => break,
            _ => {}
        }
    }
    worker.cmd_tx.send(WorkerCmd::SetTempoRatio(1.05)).unwrap();
    let mut cons = cons.expect("no ring");
    // 20 s are held, the ring takes 14 s of them
    worker.cmd_tx.send(WorkerCmd::Seek(25.0, 1)).unwrap();
    while !matches!(next().expect("no jump"), WorkerMsg::Seeked(_)) {}
    assert!(cons.is_full(), "all was sent before the jump");

    let (mut before, mut frames) = (0, 0);
    loop {
        // read first: the end is only told once the ring is empty
        let msg = worker.msg_rx.try_recv();
        while let Some(c) = cons.try_pop() {
            if let (1, ChunkData::F32(v)) = (c.generation, c.data) {
                before += v.chunks(2).filter(|f| f[0] > 0.0).count();
                frames += v.len() / 2;
            }
        }
        if matches!(msg, Ok(WorkerMsg::EndOfTrack)) {
            break;
        }
        std::thread::sleep(Duration::from_millis(1));
    }
    worker.stop();
    let _ = std::fs::remove_dir_all(dir);
    assert_eq!(before, 0, "frames from before the jump, of {frames}");
    // 5 s are left, plus at most the packet the jump landed in, all at 1.05
    assert!((42_000..=43_210).contains(&frames), "{frames} frames");
}

#[test]
fn a_jump_drops_what_automix_still_held_1074() {
    let dir = std::env::temp_dir().join(format!("auris-hold-1074-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    write_ramp(&dir.join("a.wav"), 16_000);
    let source = auris_core::Source::new_local("local", dir.to_str().unwrap());
    let uri = format!("src://{}/a.wav", source.id);
    let sources = Arc::new(SourcesManager::new(vec![source]).unwrap());

    let worker = spawn_worker(sources, uri, 0, true, false);
    // one command is read per chunk: the jump comes after a first held chunk
    worker.cmd_tx.send(WorkerCmd::SetAutomix).unwrap();
    worker.cmd_tx.send(WorkerCmd::Seek(1.0, 1)).unwrap();
    let next = || worker.msg_rx.recv_timeout(Duration::from_secs(10));
    let mut cons = None;
    loop {
        match next().expect("no BPM") {
            WorkerMsg::Ready { cons: c, .. } => cons = Some(c),
            WorkerMsg::Bpm(_) => break,
            _ => {}
        }
    }
    worker.cmd_tx.send(WorkerCmd::SetTempoRatio(1.0)).unwrap();
    let mut cons = cons.expect("no ring");
    let deadline = std::time::Instant::now() + Duration::from_secs(10);
    let mut heard = 0;
    loop {
        // read first: the end is only told once the ring is empty
        let msg = worker.msg_rx.try_recv();
        while let Some(c) = cons.try_pop() {
            // pushed before SetAutomix was read: the engine drops it after the jump
            if c.generation != 1 {
                continue;
            }
            let ChunkData::F32(v) = c.data else {
                panic!("PCM expected")
            };
            // a jump lands on a packet: 1152 frames in a WAV file
            let at = (v[0] * 32_768.0).round() as i32;
            assert!(at >= 8_000 - 1152, "frame {at} comes before the jump");
            heard += v.len();
        }
        if matches!(msg, Ok(WorkerMsg::EndOfTrack)) {
            break;
        }
        assert!(std::time::Instant::now() < deadline, "no end");
        std::thread::sleep(Duration::from_millis(5));
    }
    assert!(heard >= 8_000, "{heard} frames after the jump");
    worker.stop();
    let _ = std::fs::remove_dir_all(dir);
}
