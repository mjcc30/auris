//! Regression #351: a mono PCM chunk (e.g. a mono m3u8 radio stream, 1152
//! samples per chunk) used to panic the browser drain thread with
//! `index out of bounds: the len is 1152 but the index is 1152`
//! (karaoke else-branch reading `v[f * src_channels + 1]` with
//! `src_channels == 1`). The thread died -> no sound at all on the
//! "browser" output.

use std::sync::atomic::{AtomicBool, AtomicU8, AtomicU64};
use std::sync::{Arc, RwLock};
use std::time::Duration;

use auris_core::BrowserFrame;
use auris_player::eq::EqConfig;
use auris_player::karaoke::KaraokeCfg;
use auris_player::output::make_ring;
use auris_player::{AudioOutput, Chunk, ChunkData, OutputSpec};
use ringbuf::traits::Producer;
use tokio::sync::broadcast;

fn build_mono_browser(
    karaoke: KaraokeCfg,
) -> (
    AudioOutput,
    ringbuf::HeapProd<Chunk>,
    broadcast::Sender<BrowserFrame>,
) {
    let mut out = AudioOutput::browser_only("Navigateur");
    let (prod, cons) = make_ring(8);
    let (browser_tx, _rx) = broadcast::channel::<BrowserFrame>(16);
    let spec = OutputSpec {
        rate: 48_000,
        channels: 1,
        bits: 16,
        is_dsd_dop: false,
    };
    let eq = Arc::new(RwLock::new(EqConfig {
        enabled: false,
        bands: Vec::new(),
        version: 0,
    }));
    out.build_stream(
        &spec,
        cons,
        Arc::new(AtomicU8::new(100)),
        Arc::new(AtomicBool::new(false)),
        Arc::new(AtomicU64::new(0)),
        Arc::new(AtomicU64::new(7)),
        Arc::new(AtomicU8::new(100)),
        Arc::new(AtomicU8::new(0)),
        Arc::new(AtomicU8::new(0)),
        Arc::new(AtomicU8::new(1)),
        browser_tx.clone(),
        eq,
        Arc::new(RwLock::new(karaoke)),
    )
    .unwrap();
    (out, prod, browser_tx)
}

fn recv_pcm(mut rx: broadcast::Receiver<BrowserFrame>) -> BrowserFrame {
    let (tx, wait) = std::sync::mpsc::channel();
    std::thread::spawn(move || {
        let _ = tx.send(rx.blocking_recv());
    });
    match wait.recv_timeout(Duration::from_secs(5)) {
        Ok(Ok(frame)) => frame,
        other => panic!("aucune trame PCM recue en 5 s (thread drain panique ?) : {other:?}"),
    }
}

fn mono_chunk() -> Chunk {
    Chunk {
        generation: 7,
        data: ChunkData::F32((0..1152).map(|i| i as f32 / 1152.0 - 0.5).collect()),
    }
}

#[test]
fn drain_navigateur_mono_sans_karaoke_ne_panique_pas() {
    let (mut out, mut prod, browser_tx) = build_mono_browser(KaraokeCfg::default());
    let rx = browser_tx.subscribe();
    prod.try_push(mono_chunk()).unwrap();
    match recv_pcm(rx) {
        BrowserFrame::Pcm(samples) => {
            assert_eq!(samples.len(), 1152);
            assert!((samples[0] - (-0.5)).abs() < 1e-6);
        }
        other => panic!("trame inattendue: {other:?}"),
    }
    out.stop();
}

#[test]
fn drain_navigateur_mono_avec_karaoke_ne_panique_pas() {
    let karaoke = KaraokeCfg {
        enabled: true,
        intensity: 80,
    };
    let (mut out, mut prod, browser_tx) = build_mono_browser(karaoke);
    let rx = browser_tx.subscribe();
    prod.try_push(mono_chunk()).unwrap();
    match recv_pcm(rx) {
        BrowserFrame::Pcm(samples) => assert_eq!(samples.len(), 1152),
        other => panic!("trame inattendue: {other:?}"),
    }
    out.stop();
}
