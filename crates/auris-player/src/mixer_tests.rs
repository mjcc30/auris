//! Mixer tests: forwarding, crossfade, counters.

use std::f64::consts::FRAC_PI_2;

use super::*;
use crate::output::make_ring;
use ringbuf::traits::Consumer;

fn f32_chunk(generation: u64, v: Vec<f32>) -> Chunk {
    Chunk {
        generation,
        data: ChunkData::F32(v),
    }
}

fn pop_f32(cons: &mut Cons) -> (u64, Vec<f32>) {
    for _ in 0..200 {
        if let Some(Chunk {
            generation,
            data: ChunkData::F32(v),
        }) = cons.try_pop()
        {
            return (generation, v);
        }
        std::thread::sleep(Duration::from_millis(10));
    }
    panic!("aucun chunk reçu sur l'anneau de sortie");
}

#[test]
fn crossfade_mix_equal_power_puis_b_seul() {
    let generation = Arc::new(AtomicU64::new(1));
    let (handle, mut cons_out) = spawn_mixer(generation.clone(), 16, Arc::new(AtomicU64::new(0)));
    let (mut prod_a, cons_a) = make_ring(16);
    let (mut prod_b, cons_b) = make_ring(16);

    handle
        .cmd_tx
        .send(MixerCmd::SetSource {
            cons: cons_a,
            channels: 1,
            rate: 44100,
        })
        .unwrap();
    // the engine bumps the generation at fade start
    generation.store(2, Ordering::SeqCst);
    handle
        .cmd_tx
        .send(MixerCmd::StartCrossfade {
            cons_b,
            xf_frames: 4,
            channels: 1,
            gen_a: 1,
            gen_b: 2,
            start_at: 0,
            b_ended: Arc::default(),
        })
        .unwrap();
    prod_a.try_push(f32_chunk(1, vec![0.5; 8])).unwrap();
    prod_b.try_push(f32_chunk(2, vec![-0.5; 8])).unwrap();

    let (g, v) = pop_f32(&mut cons_out);
    assert_eq!(g, 2);
    assert_eq!(v.len(), 8);
    let wa = |t: f64| (t * FRAC_PI_2).cos() as f32;
    let wb = |t: f64| (t * FRAC_PI_2).sin() as f32;
    for (i, s) in v.iter().enumerate() {
        let t = (i as f64 / 4.0).min(1.0);
        let expected = 0.5 * wa(t) + (-0.5) * wb(t);
        assert!(
            (*s - expected).abs() < 1e-6,
            "frame {i}: attendu {expected}, reçu {s}",
        );
    }
    // the fade is finished (done=8 >= xf_frames=4): B alone, counter = xf_frames
    wait_until("the counter of the new track", || {
        handle.frames_pushed.load(Ordering::SeqCst) == 4
    });
    handle.stop();
}

#[test]
fn normal_forward_et_purge_generation_perimee() {
    let generation = Arc::new(AtomicU64::new(1));
    let (handle, mut cons_out) = spawn_mixer(generation.clone(), 16, Arc::new(AtomicU64::new(0)));
    let (mut prod_a, cons_a) = make_ring(16);
    handle
        .cmd_tx
        .send(MixerCmd::SetSource {
            cons: cons_a,
            channels: 2,
            rate: 44100,
        })
        .unwrap();

    prod_a.try_push(f32_chunk(1, vec![0.1; 4])).unwrap(); // 2 stereo frames, current generation
    let (g, v) = pop_f32(&mut cons_out);
    assert_eq!(g, 1);
    assert_eq!(v, vec![0.1; 4]);
    assert_eq!(handle.frames_pushed.load(Ordering::SeqCst), 2);

    // seek: the engine bumps the generation -> the old chunks are dropped
    generation.store(2, Ordering::SeqCst);
    prod_a.try_push(f32_chunk(1, vec![9.0; 4])).unwrap(); // stale
    prod_a.try_push(f32_chunk(2, vec![0.2; 4])).unwrap(); // new
    let (g, v) = pop_f32(&mut cons_out);
    assert_eq!(g, 2);
    assert_eq!(v, vec![0.2; 4]);
    assert_eq!(handle.frames_pushed.load(Ordering::SeqCst), 4);
    handle.stop();
}

#[test]
fn set_count_recale_le_compteur() {
    let generation = Arc::new(AtomicU64::new(1));
    let (handle, _cons_out) = spawn_mixer(generation, 8, Arc::new(AtomicU64::new(0)));
    handle.cmd_tx.send(MixerCmd::SetCount(44100 * 30)).unwrap();
    // The mixer thread applies commands asynchronously: wait for the
    // counter with a deadline instead of a fixed wall-clock sleep, which
    // flaked when the thread was descheduled under CI load (#812).
    let deadline = std::time::Instant::now() + Duration::from_secs(5);
    while handle.frames_pushed.load(Ordering::SeqCst) != 44100 * 30 {
        assert!(
            std::time::Instant::now() < deadline,
            "SetCount never applied by the mixer thread"
        );
        std::thread::sleep(Duration::from_millis(1));
    }
    handle.stop();
}

#[test]
fn cancel_crossfade_repasse_sur_b_sans_mixer() {
    let generation = Arc::new(AtomicU64::new(1));
    let (handle, mut cons_out) = spawn_mixer(generation.clone(), 16, Arc::new(AtomicU64::new(0)));
    let (_prod_a, cons_a) = make_ring(16);
    let (mut prod_b, cons_b) = make_ring(16);
    handle
        .cmd_tx
        .send(MixerCmd::SetSource {
            cons: cons_a,
            channels: 1,
            rate: 44100,
        })
        .unwrap();
    generation.store(2, Ordering::SeqCst);
    handle
        .cmd_tx
        .send(MixerCmd::StartCrossfade {
            cons_b,
            xf_frames: 100,
            channels: 1,
            gen_a: 1,
            gen_b: 2,
            start_at: 0,
            b_ended: Arc::default(),
        })
        .unwrap();
    handle.cmd_tx.send(MixerCmd::CancelCrossfade).unwrap();
    prod_b.try_push(f32_chunk(2, vec![0.7; 4])).unwrap();
    let (g, v) = pop_f32(&mut cons_out);
    assert_eq!(g, 2);
    assert_eq!(v, vec![0.7; 4]); // B as-is, no fade
    handle.stop();
}

#[test]
fn crossfade_attend_start_at_avant_de_mixer() {
    let generation = Arc::new(AtomicU64::new(1));
    let (handle, mut cons_out) = spawn_mixer(generation.clone(), 16, Arc::new(AtomicU64::new(0)));
    let (mut prod_a, cons_a) = make_ring(16);
    let (mut prod_b, cons_b) = make_ring(16);
    handle
        .cmd_tx
        .send(MixerCmd::SetSource {
            cons: cons_a,
            channels: 1,
            rate: 44100,
        })
        .unwrap();
    generation.store(2, Ordering::SeqCst);
    // fade of 4 frames starting at frame 8: A first forwarded pure
    handle
        .cmd_tx
        .send(MixerCmd::StartCrossfade {
            cons_b,
            xf_frames: 4,
            channels: 1,
            gen_a: 1,
            gen_b: 2,
            start_at: 8,
            b_ended: Arc::default(),
        })
        .unwrap();
    prod_a.try_push(f32_chunk(1, vec![0.5; 8])).unwrap();
    prod_b.try_push(f32_chunk(2, vec![-0.5; 8])).unwrap();

    let (g, v) = pop_f32(&mut cons_out);
    assert_eq!(g, 2); // re-tagged current generation
    assert_eq!(v, vec![0.5; 8]); // A as-is before start_at
    let (g, v) = pop_f32(&mut cons_out);
    assert_eq!(g, 2);
    assert_eq!(v.len(), 8); // then the mix
    handle.stop();
}

#[test]
fn start_crossfade_sans_source_branche_b_direct() {
    let generation = Arc::new(AtomicU64::new(5));
    let (handle, mut cons_out) = spawn_mixer(generation.clone(), 16, Arc::new(AtomicU64::new(0)));
    let (mut prod_b, cons_b) = make_ring(16);
    handle
        .cmd_tx
        .send(MixerCmd::StartCrossfade {
            cons_b,
            xf_frames: 10,
            channels: 1,
            gen_a: 4,
            gen_b: 5,
            start_at: 0,
            b_ended: Arc::default(),
        })
        .unwrap();
    prod_b.try_push(f32_chunk(5, vec![0.3; 2])).unwrap();
    let (g, v) = pop_f32(&mut cons_out);
    assert_eq!(g, 5);
    assert_eq!(v, vec![0.3; 2]);
    handle.stop();
}

/// Current track of 2 chunks and next track of 1, played without a fade.
fn play_next(handover: &Arc<Handover>) -> (MixerHandle, Cons, Prod, Prod) {
    let generation = Arc::new(AtomicU64::new(1));
    let (handle, cons_out) = spawn_mixer(generation, 16, Arc::new(AtomicU64::new(0)));
    let (mut prod_a, cons_a) = make_ring(16);
    let (mut prod_b, cons_b) = make_ring(16);
    prod_a.try_push(f32_chunk(1, vec![0.1; 4])).unwrap();
    prod_a.try_push(f32_chunk(1, vec![0.2; 2])).unwrap();
    prod_b.try_push(f32_chunk(1, vec![0.9; 4])).unwrap();
    handle.send(MixerCmd::SetSource {
        cons: cons_a,
        channels: 2,
        rate: 44100,
    });
    handle.send(MixerCmd::PlayNext {
        cons: cons_b,
        channels: 2,
        handover: handover.clone(),
    });
    (handle, cons_out, prod_a, prod_b)
}

fn wait_until(what: &str, done: impl Fn() -> bool) {
    let deadline = std::time::Instant::now() + Duration::from_secs(5);
    while !done() {
        assert!(std::time::Instant::now() < deadline, "{what}");
        std::thread::sleep(Duration::from_millis(1));
    }
}

#[test]
fn the_next_track_starts_after_the_last_frame_of_the_current_one_1074() {
    let ended = Arc::new(AtomicBool::new(true));
    let handover = Handover::new(ended);
    let (handle, mut out, _a, _b) = play_next(&handover);
    let heard: Vec<_> = (0..3).map(|_| pop_f32(&mut out).1).collect();
    assert_eq!(heard, [vec![0.1; 4], vec![0.2; 2], vec![0.9; 4]]);
    assert_eq!(handover.taken_at(), Some(3));
    assert_eq!(handle.position(), Some(5), "the counter goes on");
    handle.stop();
}

/// A decoder that crashed says nothing, but its side of the ring is gone.
#[test]
fn the_next_track_starts_when_the_decoder_is_gone_1074() {
    let handover = Handover::new(Arc::default());
    let (handle, mut out, a, _b) = play_next(&handover);
    assert_eq!(pop_f32(&mut out).1, [0.1; 4]);
    assert_eq!(pop_f32(&mut out).1, [0.2; 2]);
    assert_eq!(handover.taken_at(), None, "the current track is not over");
    drop(a);
    assert_eq!(pop_f32(&mut out).1, [0.9; 4]);
    handle.stop();
}

#[test]
fn a_track_already_sent_gives_way_to_the_one_before_it_1074() {
    let handover = Handover::new(Arc::new(AtomicBool::new(true)));
    let (handle, mut out, mut a, _b) = play_next(&handover);
    wait_until("never taken", || handover.taken_at().is_some());
    assert!(!handover.cancel(), "too late");
    handle.send(MixerCmd::BackToCurrent);
    wait_until("not applied", || handle.position().is_some());
    while out.try_pop().is_some() {}
    a.try_push(f32_chunk(1, vec![0.3; 2])).unwrap();
    assert_eq!(pop_f32(&mut out).1, [0.3; 2]);
    handle.stop();
}

/// The engine read the counter of the track that ends as the one of the track
/// that starts, and skipped it (#1062).
#[test]
fn the_position_is_unknown_until_the_fade_is_over_1062() {
    let generation = Arc::new(AtomicU64::new(1));
    let (handle, mut out) = spawn_mixer(generation, 16, Arc::new(AtomicU64::new(0)));
    let (mut a, cons) = make_ring(16);
    let (mut b, cons_b) = make_ring(16);
    handle.send(MixerCmd::SetSource {
        cons,
        channels: 1,
        rate: 44100,
    });
    a.try_push(f32_chunk(1, vec![0.5; 8])).unwrap();
    assert_eq!(pop_f32(&mut out).1.len(), 8);
    assert_eq!(handle.position(), Some(8));
    handle.send(MixerCmd::StartCrossfade {
        cons_b,
        xf_frames: 4,
        channels: 1,
        gen_a: 1,
        gen_b: 1,
        start_at: 8,
        b_ended: Arc::default(),
    });
    assert_eq!(handle.position(), None);
    b.try_push(f32_chunk(1, vec![0.5; 2])).unwrap();
    assert_eq!(pop_f32(&mut out).1.len(), 2);
    assert_eq!(handle.position(), None, "halfway through the fade");
    b.try_push(f32_chunk(1, vec![0.5; 2])).unwrap();
    wait_until("the fade never ended", || handle.position() == Some(4));
    handle.stop();
}

/// Fade of 4 frames from `a`, already in its ring, to a track given by the test.
fn fade(start_at: u64) -> (MixerHandle, Cons, Prod, Prod, Arc<AtomicBool>) {
    let generation = Arc::new(AtomicU64::new(1));
    let (handle, out) = spawn_mixer(generation, 16, Arc::new(AtomicU64::new(0)));
    let (mut a, cons) = make_ring(16);
    let (b, cons_b) = make_ring(16);
    a.try_push(f32_chunk(1, vec![0.5; 2])).unwrap();
    let b_ended = Arc::<AtomicBool>::default();
    handle.send(MixerCmd::SetSource {
        cons,
        channels: 1,
        rate: 44100,
    });
    handle.send(MixerCmd::StartCrossfade {
        cons_b,
        xf_frames: 4,
        channels: 1,
        gen_a: 1,
        gen_b: 1,
        start_at,
        b_ended: b_ended.clone(),
    });
    (handle, out, a, b, b_ended)
}

/// The mixer waited for frames that never come: the list stopped there.
#[test]
fn a_track_shorter_than_the_fade_ends_it_1074() {
    let (handle, mut out, _a, mut b, b_ended) = fade(0);
    b.try_push(f32_chunk(1, vec![0.5; 2])).unwrap();
    assert_eq!(pop_f32(&mut out).1.len(), 2);
    std::thread::sleep(Duration::from_millis(20));
    assert_eq!(handle.position(), None, "a slow track is waited for");
    b_ended.store(true, Ordering::SeqCst);
    wait_until("the fade never ended", || handle.position() == Some(2));
    wait_until("never drained", || handle.drained.load(Ordering::SeqCst));
    handle.stop();
}

/// The track that ends is shorter than announced: the fade cannot wait for it.
#[test]
fn a_track_that_ends_before_the_fade_gives_way_1074() {
    let (handle, mut out, a, mut b, _b_ended) = fade(100);
    b.try_push(f32_chunk(1, vec![0.9; 4])).unwrap();
    assert_eq!(pop_f32(&mut out).1, [0.5; 2]);
    drop(a);
    assert_eq!(pop_f32(&mut out).1, [0.9; 4], "alone, at full level");
    wait_until("the fade never ended", || handle.position() == Some(4));
    handle.stop();
}

#[test]
fn a_track_given_up_does_not_outlive_a_fade_1074() {
    let handover = Handover::new(Arc::default());
    let (handle, mut out, _a, _b) = play_next(&handover);
    assert!(handover.cancel());
    let (mut c, cons_b) = make_ring(16);
    c.try_push(f32_chunk(1, vec![0.7; 4])).unwrap();
    handle.send(MixerCmd::StartCrossfade {
        cons_b,
        xf_frames: 2,
        channels: 2,
        gen_a: 1,
        gen_b: 1,
        start_at: 0,
        b_ended: Arc::default(),
    });
    wait_until("the fade never ended", || handle.position() == Some(2));
    while out.try_pop().is_some() {}
    wait_until("never drained", || handle.drained.load(Ordering::SeqCst));
    handle.stop();
}
