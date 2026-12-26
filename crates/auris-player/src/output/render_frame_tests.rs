//! #1080: a chunk that ends in the middle of a frame must not hang the audio
//! callback. Each render runs in its own thread with a time limit, so that a
//! failure does not hang the suite.

use std::sync::atomic::{AtomicU8, AtomicU64};
use std::sync::{RwLock, mpsc};
use std::time::Duration;

use auris_core::BrowserFrame;
use ringbuf::traits::Producer;
use tokio::sync::broadcast;

use super::super::make_ring;
use super::{RenderState, WriteOut, render_samples};
use crate::decoder::{Chunk, ChunkData};
use crate::eq::EqConfig;
use crate::karaoke::KaraokeCfg;

/// Renders `frames` frames of `chunks`; returns the frames counted as played
/// and the output buffer.
fn render<T: WriteOut>(chunks: Vec<ChunkData>, channels: usize, frames: usize) -> (u64, Vec<T>) {
    let (tx, rx) = mpsc::channel();
    std::thread::spawn(move || {
        let (mut prod, mut cons) = make_ring(8);
        for data in chunks {
            assert!(
                prod.try_push(Chunk {
                    generation: 1,
                    data
                })
                .is_ok()
            );
        }
        let (browser_tx, _rx) = broadcast::channel::<BrowserFrame>(4);
        let mut data = vec![T::zero(); frames * channels];
        let written = render_samples(
            &mut data,
            &mut RenderState::new(),
            &mut cons,
            &AtomicU64::new(1),
            channels,
            channels,
            &RwLock::new(EqConfig::default()),
            &RwLock::new(KaraokeCfg::default()),
            1.0,
            false,
            &AtomicU8::new(0),
            &browser_tx,
            &AtomicU64::new(0),
        );
        let _ = tx.send((written, data));
    });
    rx.recv_timeout(Duration::from_secs(5))
        .expect("render_samples never returned")
}

/// Sample of channel `c` in frame `f`: tells the channel and the position apart.
fn pcm(f: usize, c: usize) -> f32 {
    (c + 1) as f32 / 10.0 + f as f32 / 1000.0
}

/// `frames` whole frames from `first`, then `extra` samples of the next one.
fn f32_chunk(first: usize, frames: usize, extra: usize, channels: usize) -> ChunkData {
    ChunkData::F32(
        (0..frames * channels + extra)
            .map(|i| pcm(first + i / channels, i % channels))
            .collect(),
    )
}

#[test]
fn half_a_frame_at_the_end_of_a_chunk_does_not_hang_the_callback_1080() {
    for (channels, extra) in [(2, 1), (6, 3)] {
        let chunks = vec![
            f32_chunk(0, 2, extra, channels),
            f32_chunk(10, 2, 0, channels),
        ];
        let (written, data) = render::<f32>(chunks, channels, 4);
        assert_eq!(written, 4, "{channels} channels");
        let expected: Vec<f32> = [0, 1, 10, 11]
            .iter()
            .flat_map(|&f| (0..channels).map(move |c| pcm(f, c)))
            .collect();
        assert_eq!(data, expected, "{channels} channels");
    }
}

#[test]
fn a_chunk_shorter_than_a_frame_is_skipped_1080() {
    let chunks = vec![f32_chunk(0, 0, 1, 2), f32_chunk(5, 2, 0, 2)];
    let (written, data) = render::<f32>(chunks, 2, 2);
    assert_eq!(written, 2);
    assert_eq!(data, vec![pcm(5, 0), pcm(5, 1), pcm(6, 0), pcm(6, 1)]);
}

#[test]
fn half_a_dop_frame_does_not_hang_the_callback_1080() {
    for (channels, extra) in [(2, 1), (6, 3)] {
        let dop = |first: usize, samples: usize| {
            ChunkData::I24Dop(
                (0..samples)
                    .map(|i| ((first + i / channels) * 16 + i % channels) as i32)
                    .collect(),
            )
        };
        let chunks = vec![dop(1, 2 * channels + extra), dop(10, 2 * channels)];
        let (written, data) = render::<i32>(chunks, channels, 4);
        assert_eq!(written, 4, "{channels} channels");
        // the 16 DSD bits, above the 8 padding bits of the 32-bit container
        let bits: Vec<i32> = data.iter().map(|w| (w >> 8) & 0xFFFF).collect();
        let expected: Vec<i32> = [1, 2, 10, 11]
            .iter()
            .flat_map(|&f| (0..channels as i32).map(move |c| f * 16 + c))
            .collect();
        assert_eq!(bits, expected, "{channels} channels");
    }
}
