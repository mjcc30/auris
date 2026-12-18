//! #753: a DSF played to the browser output used to send no sample at all:
//! the DSD decoder only produced DoP frames, which the browser drain drops.
//! The engine now converts DSD to PCM when the output cannot carry DoP.

use std::sync::Arc;
use std::time::{Duration, Instant};

use auris_core::{BrowserFrame, OutputMode, Source, Track};
use auris_player::PlayerEngine;
use auris_sources::SourcesManager;

/// DSD64 stereo DSF of `secs` seconds: a 1 kHz sine at half scale through a
/// first-order sigma-delta modulator, bits LSB-first as DSF stores them.
fn write_dsf(path: &std::path::Path, secs: u32) {
    let rate = 2_822_400u32;
    let block = 4096usize;
    let samples = rate as usize * secs as usize;
    let mut bytes = vec![0u8; samples / 8];
    let mut acc = 0.0f64;
    for n in 0..samples {
        let x = 0.5 * (2.0 * std::f64::consts::PI * 1000.0 * n as f64 / rate as f64).sin();
        let bit = acc + x >= 0.0;
        acc += x - if bit { 1.0 } else { -1.0 };
        if bit {
            bytes[n / 8] |= 1 << (n % 8);
        }
    }
    // Same signal on both channels, block-interleaved per channel.
    let mut data = Vec::with_capacity(bytes.len() * 2);
    for chunk in bytes.chunks(block) {
        let mut b = chunk.to_vec();
        b.resize(block, 0x69); // DSD idle pattern pads the last block
        data.extend_from_slice(&b);
        data.extend_from_slice(&b);
    }
    let mut v = Vec::new();
    v.extend_from_slice(b"DSD ");
    v.extend_from_slice(&28u64.to_le_bytes());
    v.extend_from_slice(&0u64.to_le_bytes());
    v.extend_from_slice(&0u64.to_le_bytes());
    v.extend_from_slice(b"fmt ");
    v.extend_from_slice(&52u64.to_le_bytes());
    v.extend_from_slice(&1u32.to_le_bytes()); // version
    v.extend_from_slice(&0u32.to_le_bytes()); // raw DSD
    v.extend_from_slice(&2u32.to_le_bytes()); // channel type: stereo
    v.extend_from_slice(&2u32.to_le_bytes()); // channels
    v.extend_from_slice(&rate.to_le_bytes());
    v.extend_from_slice(&1u32.to_le_bytes()); // bits per sample
    v.extend_from_slice(&(samples as u64).to_le_bytes());
    v.extend_from_slice(&(block as u32).to_le_bytes());
    v.extend_from_slice(&0u32.to_le_bytes());
    v.extend_from_slice(b"data");
    v.extend_from_slice(&((data.len() + 12) as u64).to_le_bytes());
    v.extend_from_slice(&data);
    std::fs::write(path, v).unwrap();
}

#[test]
fn dsf_to_the_browser_output_sends_audible_pcm_753() {
    let dir = std::env::temp_dir().join(format!("auris-753-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    write_dsf(&dir.join("a.dsf"), 3);
    let source = Source::new_local("local", dir.to_str().unwrap());
    let uri = format!("src://{}/a.dsf", source.id);
    let sources = Arc::new(SourcesManager::new(vec![source]).unwrap());
    let engine = PlayerEngine::start(sources, None, 100, false);
    engine.set_output_mode(OutputMode::Browser);
    let mut rx = engine.browser_tx.subscribe();
    engine.play_queue(vec![Track::new(uri, "a".into())], 0);

    let deadline = Instant::now() + Duration::from_secs(10);
    let (mut sum_sq, mut n) = (0.0f64, 0usize);
    while n < 44_100 && Instant::now() < deadline {
        match rx.try_recv() {
            Ok(BrowserFrame::Pcm(s)) => {
                sum_sq += s.iter().map(|&x| f64::from(x) * f64::from(x)).sum::<f64>();
                n += s.len();
            }
            Ok(_) => {}
            Err(_) => std::thread::sleep(Duration::from_millis(10)),
        }
    }
    engine.stop();
    let _ = std::fs::remove_dir_all(dir);
    assert!(
        n >= 44_100,
        "the browser received {n} samples of a DSF in 10 s"
    );
    let rms = (sum_sq / n as f64).sqrt();
    assert!(rms > 1e-3, "the browser received silence (rms {rms})");
}
