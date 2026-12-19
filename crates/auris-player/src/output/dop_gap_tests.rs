//! #826: a DoP stream must stay DoP through pauses, stops and track changes:
//! PCM zeros make the DAC leave its DSD mode, heard as a click.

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

const MUSIC: i32 = 0x1234;
const IDLE: i32 = 0x6969;

/// 24-bit words sent to the DAC for one callback of `frames` stereo frames.
fn render(
    state: &mut RenderState,
    cons: &mut Cons,
    generation: &AtomicU64,
    frames: usize,
) -> Vec<i32> {
    let (browser_tx, _rx) = broadcast::channel::<BrowserFrame>(4);
    let mut data = vec![0i32; 2 * frames];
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
    data.iter().map(|w| (w >> 8) & 0xFF_FFFF).collect()
}

/// What the DSD decoder sends: markers starting at 0x05, alternating.
fn dsd_chunk(generation: u64, frames: usize) -> Chunk {
    let word = |i: usize| ([0x05, 0xFA][(i / 2) % 2] << 16) | MUSIC;
    Chunk {
        generation,
        data: ChunkData::I24Dop((0..frames * 2).map(word).collect()),
    }
}

/// DSD bits of each frame, after checking that the DoP markers never break.
fn dsd_bits(words: &[i32]) -> Vec<i32> {
    for (i, frame) in words.chunks(2).enumerate() {
        let marker = [0x05, 0xFA][i % 2];
        assert_eq!(frame[0] >> 16, marker, "left marker of frame {i}");
        assert_eq!(frame[1] >> 16, marker, "right marker of frame {i}");
    }
    words.chunks(2).map(|f| f[0] & 0xFFFF).collect()
}

#[test]
fn dop_markers_never_break_around_a_gap_826() {
    let (mut prod, mut cons) = make_ring(8);
    let generation = AtomicU64::new(1);
    let mut state = RenderState::for_dac(352_800, true);

    let mut sent = render(&mut state, &mut cons, &generation, 3); // before the music
    prod.try_push(dsd_chunk(1, 5)).unwrap();
    sent.extend(render(&mut state, &mut cons, &generation, 4));
    state.paused = true;
    sent.extend(render(&mut state, &mut cons, &generation, 3));
    state.paused = false;
    sent.extend(render(&mut state, &mut cons, &generation, 2)); // the rest, then nothing
    generation.store(2, Ordering::Relaxed); // next track
    prod.try_push(dsd_chunk(2, 4)).unwrap();
    sent.extend(render(&mut state, &mut cons, &generation, 4));

    let (m, s) = (MUSIC, IDLE);
    assert_eq!(
        dsd_bits(&sent),
        [s, s, s, m, m, m, m, s, s, s, m, s, m, m, m, m]
    );
}
