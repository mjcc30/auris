//! #822: the play button after a stop showed "playing" without any sound:
//! `resume` set the status while the stop had already ended the decoder.

use std::sync::Arc;
use std::time::{Duration, Instant};

use auris_core::{BrowserFrame, OutputMode, PlayStatus, Source, Track};
use auris_player::PlayerEngine;
use auris_sources::SourcesManager;

/// 5 s of a constant 16-bit stereo signal at 44.1 kHz.
fn write_wav(path: &std::path::Path) {
    let data: Vec<u8> = std::iter::repeat_n(8_000i16.to_le_bytes(), 44_100 * 2 * 5)
        .flatten()
        .collect();
    let mut v = Vec::new();
    v.extend_from_slice(b"RIFF");
    v.extend_from_slice(&(36 + data.len() as u32).to_le_bytes());
    v.extend_from_slice(b"WAVEfmt ");
    v.extend_from_slice(&16u32.to_le_bytes());
    v.extend_from_slice(&1u16.to_le_bytes()); // PCM
    v.extend_from_slice(&2u16.to_le_bytes());
    v.extend_from_slice(&44_100u32.to_le_bytes());
    v.extend_from_slice(&(44_100u32 * 4).to_le_bytes());
    v.extend_from_slice(&4u16.to_le_bytes());
    v.extend_from_slice(&16u16.to_le_bytes());
    v.extend_from_slice(b"data");
    v.extend_from_slice(&(data.len() as u32).to_le_bytes());
    v.extend_from_slice(&data);
    std::fs::write(path, v).unwrap();
}

fn wait(what: &str, mut done: impl FnMut() -> bool) {
    let deadline = Instant::now() + Duration::from_secs(10);
    while !done() {
        assert!(Instant::now() < deadline, "{what}");
        std::thread::sleep(Duration::from_millis(10));
    }
}

#[test]
fn play_after_a_stop_restarts_the_track_shown_822() {
    let dir = std::env::temp_dir().join(format!("auris-822-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let source = Source::new_local("local", dir.to_str().unwrap());
    let queue = ["a", "b"]
        .map(|n| {
            write_wav(&dir.join(format!("{n}.wav")));
            Track::new(format!("src://{}/{n}.wav", source.id), n.into())
        })
        .to_vec();
    let sources = Arc::new(SourcesManager::new(vec![source]).unwrap());
    let engine = PlayerEngine::start(sources, None, 100, false);
    engine.set_output_mode(OutputMode::Browser);
    let mut rx = engine.browser_tx.subscribe();
    let mut sound = move || {
        std::iter::from_fn(|| rx.try_recv().ok())
            .any(|f| matches!(f, BrowserFrame::Pcm(s) if s.iter().any(|x| *x != 0.0)))
    };

    engine.play_queue(queue, 1);
    wait("the track never started", &mut sound);
    engine.stop();
    wait("the engine did not stop", || {
        engine.state().status == PlayStatus::Stopped
    });
    while sound() {} // what was still in the channel

    engine.resume();
    wait("no sound after the play button", &mut sound);
    let st = engine.state();
    assert_eq!(st.status, PlayStatus::Playing);
    assert_eq!(st.queue_index, Some(1), "another track was started");

    engine.stop();
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn play_or_pause_with_nothing_loaded_stays_stopped_822() {
    let sources = Arc::new(SourcesManager::new(vec![]).unwrap());
    let engine = PlayerEngine::start(sources, None, 100, false);
    let mut events = engine.events.subscribe();
    for (volume, command) in [
        (31, PlayerEngine::resume as fn(&PlayerEngine)),
        (32, PlayerEngine::pause),
    ] {
        command(&engine);
        // only the engine thread publishes this state, after the command
        engine.set_volume(volume);
        let handled = format!("\"volume\":{volume}");
        wait("the engine does not answer", || {
            std::iter::from_fn(|| events.try_recv().ok())
                .any(|e| serde_json::to_string(&e).unwrap().contains(&handled))
        });
        assert_eq!(engine.state().status, PlayStatus::Stopped);
    }
}
