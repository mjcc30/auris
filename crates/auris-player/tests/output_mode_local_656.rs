//! #656: started in "Play here" mode, the engine plays through a browser-only
//! output (no DAC). Switching back to Local only flipped a flag: the PCM kept
//! going to the browser, the DAC was never reopened and stayed silent.

use std::sync::Arc;
use std::time::{Duration, Instant};

use auris_core::{OutputMode, PlayStatus, PlayerState, Source, Track, WsEvent};
use auris_player::PlayerEngine;
use auris_sources::SourcesManager;

/// Writes a 16-bit mono PCM WAV of `secs` seconds at 8 kHz.
fn write_wav(path: &std::path::Path, secs: u32) {
    let rate = 8_000u32;
    let frames = rate * secs;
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

fn wait_until(engine: &PlayerEngine, what: &str, cond: impl Fn(&PlayerState) -> bool) {
    let deadline = Instant::now() + Duration::from_secs(10);
    while !cond(&engine.state()) {
        assert!(Instant::now() < deadline, "{what}: {:?}", engine.state());
        std::thread::sleep(Duration::from_millis(20));
    }
}

#[test]
fn back_to_local_reopens_the_dac_instead_of_staying_on_the_browser_656() {
    let dir = std::env::temp_dir().join(format!("auris-656-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    write_wav(&dir.join("a.wav"), 20);
    let source = Source::new_local("local", dir.to_str().unwrap());
    let uri = format!("src://{}/a.wav", source.id);
    let sources = Arc::new(SourcesManager::new(vec![source]).unwrap());
    let engine = PlayerEngine::start(sources, None, 10, false);

    engine.set_output_mode(OutputMode::Browser);
    engine.play_queue(vec![Track::new(uri, "a".into())], 0);
    wait_until(&engine, "browser playback never started", |st| {
        st.status == PlayStatus::Playing && st.output_backend == "navigateur"
    });

    let mut events = engine.events.subscribe();
    engine.set_output_mode(OutputMode::Local);

    // Either the DAC is reopened, or (no sound card, as on CI) the failure
    // to open it is reported. Silently staying on the browser is the bug.
    let deadline = Instant::now() + Duration::from_secs(5);
    let mut outcome = None;
    while outcome.is_none() && Instant::now() < deadline {
        if engine.state().output_backend != "navigateur" {
            outcome = Some("reopened");
        }
        while let Ok(ev) = events.try_recv() {
            if matches!(ev, WsEvent::Message { kind, .. } if kind == "error") {
                outcome = Some("reported");
            }
        }
        std::thread::sleep(Duration::from_millis(20));
    }
    engine.stop();
    let _ = std::fs::remove_dir_all(dir);
    assert!(
        outcome.is_some(),
        "Local mode kept the browser-only output without reopening the DAC"
    );
}
