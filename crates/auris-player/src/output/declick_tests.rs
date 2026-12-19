//! #815: the DAC must never receive an abrupt jump when the sound starts or
//! stops (track change, seek, stop, underrun): a jump is heard as a click.

use std::sync::RwLock;
use std::sync::atomic::{AtomicU8, AtomicU64, Ordering};

use auris_core::BrowserFrame;
use ringbuf::traits::Producer;
use tokio::sync::broadcast;

use super::super::{Cons, make_ring};
use super::{RenderState, render_samples};
use crate::decoder::{Chunk, ChunkData};
use crate::eq::EqConfig;
use crate::karaoke::KaraokeCfg;

/// Loudest step allowed between two consecutive frames: far above the slope of
/// the constant signal used here (0), far below a cut from 0.8 to 0.
const MAX_STEP: f32 = 0.02;

fn render(state: &mut RenderState, cons: &mut Cons, generation: &AtomicU64) -> Vec<f32> {
    let (browser_tx, _rx) = broadcast::channel::<BrowserFrame>(4);
    let mut data = vec![0.0f32; 2 * 1024];
    render_samples(
        &mut data,
        state,
        cons,
        generation,
        2,
        2,
        &RwLock::new(EqConfig::default()),
        &RwLock::new(KaraokeCfg::default()),
        1.0,
        false,
        &AtomicU8::new(0),
        &browser_tx,
        &AtomicU64::new(0),
    );
    data
}

fn loud_chunk(frames: usize) -> Chunk {
    Chunk {
        generation: 1,
        data: ChunkData::F32(vec![0.8; frames * 2]),
    }
}

fn biggest_step(samples: &[f32]) -> f32 {
    samples
        .iter()
        .zip(&samples[2..])
        .map(|(a, b)| (b - a).abs())
        .fold(0.0, f32::max)
}

#[test]
fn sound_that_runs_out_fades_to_silence_815() {
    let (mut prod, mut cons) = make_ring(8);
    let generation = AtomicU64::new(1);
    let mut state = RenderState::new();
    prod.try_push(loud_chunk(1_500)).unwrap();

    let mut heard = render(&mut state, &mut cons, &generation);
    heard.extend(render(&mut state, &mut cons, &generation));

    let step = biggest_step(&heard);
    assert!(step <= MAX_STEP, "jump of {step} when the sound stops");
    assert_eq!(heard.last(), Some(&0.0), "ends in silence");
}

#[test]
fn track_change_fades_the_old_track_815() {
    let (mut prod, mut cons) = make_ring(8);
    let generation = AtomicU64::new(1);
    let mut state = RenderState::new();
    for _ in 0..4 {
        prod.try_push(loud_chunk(1_024)).unwrap();
    }

    let mut heard = render(&mut state, &mut cons, &generation);
    generation.store(2, Ordering::Relaxed); // start_track / seek / stop
    heard.extend(render(&mut state, &mut cons, &generation));

    let step = biggest_step(&heard);
    assert!(step <= MAX_STEP, "jump of {step} at the track change");
    assert_eq!(heard.last(), Some(&0.0), "the old track is gone");
}

#[test]
fn pause_fades_out_and_keeps_the_rest_of_the_track_815() {
    let (mut prod, mut cons) = make_ring(8);
    let generation = AtomicU64::new(1);
    let mut state = RenderState::new();
    for _ in 0..3 {
        prod.try_push(loud_chunk(1_024)).unwrap();
    }

    let mut heard = render(&mut state, &mut cons, &generation);
    state.paused = true;
    heard.extend(render(&mut state, &mut cons, &generation));
    assert_eq!(heard.last(), Some(&0.0), "paused");
    state.paused = false;
    heard.extend(render(&mut state, &mut cons, &generation));
    heard.extend(render(&mut state, &mut cons, &generation));

    let step = biggest_step(&heard);
    assert!(step <= MAX_STEP, "jump of {step} around the pause");
    assert_eq!(heard.last(), Some(&0.8), "nothing was skipped");
}

#[test]
fn a_seek_without_silence_crosses_over_815() {
    let (mut prod, mut cons) = make_ring(8);
    let generation = AtomicU64::new(1);
    let mut state = RenderState::new();
    prod.try_push(loud_chunk(2_048)).unwrap();

    let mut heard = render(&mut state, &mut cons, &generation);
    generation.store(2, Ordering::Relaxed);
    prod.try_push(Chunk {
        generation: 2,
        data: ChunkData::F32(vec![-0.8; 2 * 1_024]),
    })
    .unwrap();
    heard.extend(render(&mut state, &mut cons, &generation));

    let step = biggest_step(&heard);
    assert!(step <= MAX_STEP, "jump of {step} at the seek");
    assert_eq!(heard.last(), Some(&-0.8));
}

#[test]
fn a_new_dac_stream_fades_in_815() {
    let (mut prod, mut cons) = make_ring(8);
    let mut state = RenderState::for_dac(44_100, false);
    prod.try_push(loud_chunk(1_024)).unwrap();

    let heard = render(&mut state, &mut cons, &AtomicU64::new(1));

    assert_eq!(heard[0], 0.0);
    assert!(biggest_step(&heard) <= MAX_STEP);
    assert_eq!(heard.last(), Some(&0.8));
}

#[test]
fn sound_that_starts_after_silence_fades_in_815() {
    let (mut prod, mut cons) = make_ring(8);
    let generation = AtomicU64::new(1);
    let mut state = RenderState::new();

    let mut heard = render(&mut state, &mut cons, &generation); // silence
    prod.try_push(loud_chunk(1_024)).unwrap();
    heard.extend(render(&mut state, &mut cons, &generation));

    let step = biggest_step(&heard);
    assert!(step <= MAX_STEP, "jump of {step} when the sound starts");
    assert_eq!(heard.last(), Some(&0.8), "then plays at full level");
}
