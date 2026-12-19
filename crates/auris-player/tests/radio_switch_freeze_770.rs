//! #770 live reproduction with real data: while a DSD128 archive.org track
//! plays (browser output), selecting the RTL web radio used to freeze the
//! engine thread on the previous track — `WorkerHandle::stop` blocked in
//! `join()` on a worker stuck in network I/O (open, stream-cache wait, HTTP
//! read) — with no error surfaced and the player bar frozen on the old track.
//!
//! Run manually (network required: archive.org + rtl.ice.infomaniak.ch):
//!   cargo test -p auris-player --test radio_switch_freeze_770 -- --ignored --nocapture
//!
//! Two scenarios, each printing MEASURE lines from the switch command:
//! `t_current_s` (state.current shows RTL) and `t_sound_s` (position
//! advances on RTL):
//! - `radio_switch_during_playback_770`: the issue's scenario, switch
//!   mid-playback;
//! - `radio_switch_during_open_770`: switch while the DSD128 worker is still
//!   inside its network open (the acceptance criterion's "bascule
//!   immédiate") — the worker checks no command there, so `join()` blocks
//!   for the whole remaining open before the fix.
//!
//! Note: `t_sound_s` depends on the radio endpoint actually delivering
//! (Icecast endpoints behind the hostname can be degraded); `t_current_s` is
//! the metric the #770 fix improves.

use std::sync::Arc;
use std::time::{Duration, Instant};

use auris_core::{OutputMode, PlayStatus, Source, SourceKind, Track};
use auris_player::PlayerEngine;
use auris_sources::SourcesManager;

/// `Joni Mitchell - Blue` (DSD128 DSF) on Internet Archive — the issue's track.
const DSD128_URI: &str = "src://archive/file/joni-mitchell-blue-sacd-dsd128-1971-2023/Joni Mitchell - Blue (DCC Gold, GZS 1132)  DSD128/05 Blue.dsf";
/// RTL web radio — the issue's radio.
const RTL_URL: &str = "https://rtl.ice.infomaniak.ch/rtl-128.mp3";

fn wait_for(deadline: Duration, what: &str, mut cond: impl FnMut() -> bool) -> bool {
    let start = Instant::now();
    while start.elapsed() < deadline {
        if cond() {
            return true;
        }
        std::thread::sleep(Duration::from_millis(200));
    }
    eprintln!("timeout waiting for {what}");
    false
}

/// Plays the DSD128 archive.org track, switches to the RTL radio at the
/// chosen moment, and measures how long the engine takes to show RTL
/// (`t_current_s`) and to actually play it (`t_sound_s`).
fn switch_scenario(label: &str, switch_when_playing: bool) {
    // Stream-cache data dir: AURIS_TEST_DATA_DIR (on the dev workstation point
    // it at D:, disk C: is nearly full), else the OS temp dir. One dir per
    // scenario: the stream cache must not be shared between runs.
    let base = std::env::var("AURIS_TEST_DATA_DIR")
        .map(std::path::PathBuf::from)
        .unwrap_or_else(|_| std::env::temp_dir());
    let data = base.join(format!("auris-770-{label}-{}", std::process::id()));
    let _ = std::fs::create_dir_all(&data);
    let source = Source {
        id: "archive".into(),
        name: "Archive".into(),
        kind: SourceKind::Archive,
        enabled: true,
    };
    let sources =
        Arc::new(SourcesManager::with_data_dir(vec![source], Some(data.clone())).unwrap());
    let engine = PlayerEngine::start(sources, None, 100, false);
    engine.set_output_mode(OutputMode::Browser);

    let mut blue = Track::new(DSD128_URI.into(), "archive".into());
    blue.title = "Blue".into();
    let t_play = Instant::now();
    engine.play_queue(vec![blue], 0);

    if switch_when_playing {
        // The issue's scenario: wait until the DSD128 track actually plays.
        let playing = wait_for(Duration::from_secs(150), "DSD128 playback", || {
            let st = engine.state();
            st.status == PlayStatus::Playing && st.position_secs > 3.0
        });
        assert!(
            playing,
            "the DSD128 archive.org track never reached playing past 3 s"
        );
    } else {
        // "Bascule immédiate": switch while the worker is still inside its
        // network open (metadata, redirect, tail probe — no command check).
        std::thread::sleep(Duration::from_millis(500));
    }
    eprintln!(
        "MEASURE {label} switch_at_s={:.1} pos_at_switch={:.1}",
        t_play.elapsed().as_secs_f64(),
        engine.state().position_secs
    );

    // The user selects the RTL radio.
    let mut rtl = Track::new(RTL_URL.into(), "radio".into());
    rtl.title = "RTL".into();
    let t0 = Instant::now();
    engine.play_queue(vec![rtl], 0);

    // t_current: the player bar must show RTL, not the frozen previous track.
    let shown = wait_for(Duration::from_secs(90), "state.current = RTL", || {
        engine.state().current.as_ref().map(|t| t.title.as_str()) == Some("RTL")
    });
    let t_current = t0.elapsed();

    // t_sound: the position advances on RTL (the stream actually plays).
    let pos0 = engine.state().position_secs;
    let sounding = wait_for(Duration::from_secs(60), "RTL position advancing", || {
        let st = engine.state();
        st.current.as_ref().map(|t| t.title.as_str()) == Some("RTL")
            && st.position_secs > pos0 + 0.5
    });
    let t_sound = t0.elapsed();

    eprintln!(
        "MEASURE {label} shown={shown} t_current_s={:.1} sounding={sounding} t_sound_s={:.1}",
        t_current.as_secs_f64(),
        t_sound.as_secs_f64()
    );
    engine.stop();
    let _ = std::fs::remove_dir_all(&data);

    assert!(
        shown,
        "{label}: state.current never showed RTL within 90 s (#770)"
    );
    // #770: the switch must not leave the engine frozen on the previous
    // track. Before the fix the engine thread blocked in `WorkerHandle::stop`'s
    // `join()` for the whole duration of the worker's blocked I/O (network
    // open, up to the 45 s stream-cache read wait); the fix bounds the wait
    // (3 s) and shows the requested track as soon as the command is processed.
    assert!(
        t_current < Duration::from_secs(20),
        "{label}: switch took {:.1}s to show RTL — engine frozen on the previous track (#770)",
        t_current.as_secs_f64()
    );
}

#[test]
#[ignore = "live network test (archive.org + RTL radio): run manually with --ignored --nocapture"]
fn radio_switch_during_playback_770() {
    switch_scenario("during_playback", true);
}

#[test]
#[ignore = "live network test (archive.org + RTL radio): run manually with --ignored --nocapture"]
fn radio_switch_during_open_770() {
    switch_scenario("during_open", false);
}
