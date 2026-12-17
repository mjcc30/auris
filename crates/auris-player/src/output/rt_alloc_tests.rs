use std::sync::RwLock;
use std::sync::atomic::{AtomicU8, AtomicU64};

use auris_core::BrowserFrame;
use ringbuf::traits::Producer;
use tokio::sync::broadcast;

use super::super::make_ring;
use super::{RenderState, render_samples};
use crate::decoder::{Chunk, ChunkData};
use crate::eq::{EqBandParams, EqConfig};
use crate::karaoke::KaraokeCfg;

#[test]
fn render_samples_dac_local_zero_allocation_606() {
    let (mut prod, mut cons) = make_ring(4);
    prod.try_push(Chunk {
        generation: 1,
        data: ChunkData::F32(vec![0.25; 1024]),
    })
    .unwrap();
    let mut state = RenderState::new();
    let generation = AtomicU64::new(1);
    let eq = RwLock::new(EqConfig::for_stream(
        true,
        vec![EqBandParams {
            freq_hz: 1000,
            gain_db: 3.0,
        }],
        44_100,
        2,
    ));
    let karaoke = RwLock::new(KaraokeCfg {
        enabled: true,
        intensity: 50,
    });
    let out_mode = AtomicU8::new(0); // local DAC
    let (browser_tx, _rx) = broadcast::channel::<BrowserFrame>(4);
    let frames_out = AtomicU64::new(0);
    let mut data = vec![0.0f32; 32];

    // First callback adopts pre-built EQ and pops chunk into stash.
    let _ = render_samples(
        &mut data,
        &mut state,
        &mut cons,
        &generation,
        2,
        2,
        &eq,
        &karaoke,
        0.8,
        true,
        &out_mode,
        &browser_tx,
        &frames_out,
    );

    for iter in 0..20 {
        let (written, allocs, deallocs) = crate::test_alloc::count_heap_ops(|| {
            render_samples(
                &mut data,
                &mut state,
                &mut cons,
                &generation,
                2,
                2,
                &eq,
                &karaoke,
                0.8,
                true,
                &out_mode,
                &browser_tx,
                &frames_out,
            )
        });
        assert_eq!(written, 16);
        assert_eq!(allocs, 0, "local DAC callback #{iter} allocated {allocs}");
        assert_eq!(
            deallocs, 0,
            "local DAC callback #{iter} deallocated {deallocs}"
        );
    }
}

#[test]
fn render_samples_jouer_ici_sans_recepteur_zero_allocation_606() {
    let (mut prod, mut cons) = make_ring(4);
    prod.try_push(Chunk {
        generation: 1,
        data: ChunkData::F32(vec![0.5; 512]),
    })
    .unwrap();
    let mut state = RenderState::new();
    let generation = AtomicU64::new(1);
    let eq = RwLock::new(EqConfig::default());
    let karaoke = RwLock::new(KaraokeCfg::default());
    let out_mode = AtomicU8::new(1); // "Play here"
    let (browser_tx, rx) = broadcast::channel::<BrowserFrame>(4);
    drop(rx); // no browser subscriber connected
    let frames_out = AtomicU64::new(0);
    let mut data = vec![0.0f32; 16];

    let _ = render_samples(
        &mut data,
        &mut state,
        &mut cons,
        &generation,
        2,
        2,
        &eq,
        &karaoke,
        1.0,
        true,
        &out_mode,
        &browser_tx,
        &frames_out,
    );

    let (written, allocs, deallocs) = crate::test_alloc::count_heap_ops(|| {
        render_samples(
            &mut data,
            &mut state,
            &mut cons,
            &generation,
            2,
            2,
            &eq,
            &karaoke,
            1.0,
            true,
            &out_mode,
            &browser_tx,
            &frames_out,
        )
    });
    assert_eq!(written, 8);
    assert!(data.iter().all(|&s| s == 0.0));
    assert_eq!(
        allocs, 0,
        "Play here without subscribers allocated {allocs} times"
    );
    assert_eq!(
        deallocs, 0,
        "Play here without subscribers deallocated {deallocs} times"
    );
}

#[test]
fn render_samples_jouer_ici_reutilise_tampon_zero_allocation_606() {
    let (mut prod, mut cons) = make_ring(4);
    let src: Vec<f32> = (0..4096).map(|i| ((i % 16) as f32) * 0.05).collect();
    prod.try_push(Chunk {
        generation: 1,
        data: ChunkData::F32(src),
    })
    .unwrap();
    let mut state = RenderState::new();
    let generation = AtomicU64::new(1);
    let eq = RwLock::new(EqConfig::default());
    let karaoke = RwLock::new(KaraokeCfg::default());
    let out_mode = AtomicU8::new(1); // "Play here"
    let (browser_tx, mut rx) = broadcast::channel::<BrowserFrame>(4);
    let frames_out = AtomicU64::new(0);
    let mut data = vec![0.0f32; 16];

    // Warm up the reusable pool (broadcast channel capacity = 4 -> 6 frames).
    for _ in 0..6 {
        let _ = render_samples(
            &mut data,
            &mut state,
            &mut cons,
            &generation,
            2,
            2,
            &eq,
            &karaoke,
            0.5,
            true,
            &out_mode,
            &browser_tx,
            &frames_out,
        );
        let frame = rx.try_recv().expect("expected browser frame during warmup");
        assert!(matches!(frame, BrowserFrame::Pcm(ref s) if s.len() == 16));
    }

    // Steady state: 20 callbacks must perform 0 allocations and 0 deallocations.
    for iter in 0..20 {
        let (written, allocs, deallocs) = crate::test_alloc::count_heap_ops(|| {
            render_samples(
                &mut data,
                &mut state,
                &mut cons,
                &generation,
                2,
                2,
                &eq,
                &karaoke,
                0.5,
                true,
                &out_mode,
                &browser_tx,
                &frames_out,
            )
        });
        assert_eq!(written, 8);
        assert!(data.iter().all(|&s| s == 0.0));
        assert_eq!(
            allocs, 0,
            "Play here steady-state callback #{iter} allocated {allocs} times"
        );
        assert_eq!(
            deallocs, 0,
            "Play here steady-state callback #{iter} deallocated {deallocs} times"
        );
        match rx.try_recv() {
            Ok(BrowserFrame::Pcm(samples)) => {
                assert_eq!(samples.len(), 16);
                assert!((samples[1] - 0.025).abs() < 1e-6);
            }
            other => panic!("unexpected browser frame: {other:?}"),
        }
    }
}
