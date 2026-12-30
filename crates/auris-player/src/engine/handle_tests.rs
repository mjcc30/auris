//! Two quick changes of one setting: the first never comes back (#1113).

use std::fmt::Debug;

use auris_core::VolumeMode;

use super::*;

const ROUNDS: usize = 5_000;

fn started() -> Arc<PlayerEngine> {
    let sources = Arc::new(SourcesManager::new(vec![]).unwrap());
    PlayerEngine::start(sources, None, 10, false)
}

/// Makes the two changes [`ROUNDS`] times, and reads until the engine has done
/// both: only the second one may be seen.
fn never_comes_back<T: PartialEq + Debug>(
    first: impl Fn(&PlayerEngine),
    second: impl Fn(&PlayerEngine),
    read: impl Fn(&PlayerEngine) -> T,
    want: T,
) {
    let e = started();
    let mut back = 0;
    for _ in 0..ROUNDS {
        first(&e);
        second(&e);
        let (done, mut wait) = tokio::sync::oneshot::channel();
        e.send(Command::Settled(done));
        let mut wrong = false;
        loop {
            let settled = wait.try_recv().is_ok();
            wrong |= read(&e) != want;
            if settled {
                break;
            }
        }
        back += usize::from(wrong);
    }
    assert_eq!(back, 0, "times out of {ROUNDS} without {want:?}");
}

#[test]
fn an_old_repeat_never_comes_back_1113() {
    never_comes_back(
        |e| e.set_repeat_and_stop(RepeatMode::Off, StopAfter::Once),
        |e| e.set_repeat(RepeatMode::All),
        |e| (e.state().repeat, e.state().stop_after),
        (RepeatMode::All, StopAfter::No),
    );
}

#[test]
fn an_old_volume_never_comes_back_1113() {
    never_comes_back(
        |e| e.set_volume(3),
        |e| e.set_volume(7),
        |e| e.state().volume,
        7,
    );
}

#[test]
fn an_old_mute_never_comes_back_1113() {
    never_comes_back(
        |e| e.set_muted(true),
        |e| e.set_muted(false),
        |e| e.state().muted,
        false,
    );
}

#[test]
fn an_old_shuffle_never_comes_back_1113() {
    never_comes_back(
        |e| e.set_shuffle(false),
        |e| e.set_shuffle(true),
        |e| e.state().shuffle,
        true,
    );
}

#[test]
fn an_old_output_never_comes_back_1113() {
    never_comes_back(
        |e| e.set_output_mode(OutputMode::Browser),
        |e| e.set_output_mode(OutputMode::Local),
        |e| e.state().output_mode,
        OutputMode::Local,
    );
    never_comes_back(
        |e| e.set_cast_output(Some("kitchen".into())),
        |e| e.set_cast_output(Some("attic".into())),
        |e| (e.state().output_mode, e.state().audio_device),
        (OutputMode::Cast, Some("cast:attic".to_string())),
    );
}

#[test]
fn an_old_exclusive_mode_never_comes_back_1113() {
    never_comes_back(
        |e| e.set_exclusive(true),
        |e| e.set_exclusive(false),
        |e| e.exclusive_enabled(),
        false,
    );
}

/// The maximum is part of the change: a volume above it is never shown, and a
/// maximum just raised counts at once.
#[test]
fn a_volume_never_passes_the_maximum_1113() {
    let with_max = |max_volume| PlaybackSettings {
        max_volume,
        ..Default::default()
    };
    never_comes_back(
        |e| e.apply_playback(&with_max(5)),
        |e| e.set_volume(9),
        |e| (e.state().volume, e.state().max_volume),
        (5, 5),
    );
    never_comes_back(
        |e| {
            e.apply_playback(&with_max(5));
            e.apply_playback(&with_max(100));
        },
        |e| e.set_volume(9),
        |e| (e.state().volume, e.state().max_volume),
        (9, 100),
    );
}

#[tokio::test]
async fn each_change_is_published_once_with_the_last_values_1113() {
    let e = started();
    let mut events = e.events.subscribe();
    e.set_volume(4);
    e.set_volume(6);
    e.set_muted(true);
    e.set_repeat(RepeatMode::All);
    e.set_shuffle(true);
    e.set_output_mode(OutputMode::Browser);
    e.apply_playback(&PlaybackSettings {
        volume_mode: VolumeMode::Disabled,
        ..Default::default()
    });
    e.settled().await;
    let mut last = None;
    for n in 0..7 {
        match events.try_recv() {
            Ok(WsEvent::State(st)) => last = Some(st),
            other => panic!("event {n}: {other:?}"),
        }
    }
    assert!(events.try_recv().is_err(), "published more than once");
    let st = last.unwrap();
    assert_eq!((st.volume, st.muted), (6, true));
    assert_eq!((st.repeat, st.shuffle), (RepeatMode::All, true));
    assert_eq!(st.output_mode, OutputMode::Browser);
    assert_eq!(st.volume_mode, "disabled");
}

/// A DAC chosen just before another output: the engine comes to the DAC when
/// the state already shows what was asked for after it.
#[test]
fn a_chosen_dac_does_not_hide_the_output_asked_after_it_1113() {
    use crate::output::AudioOutput;
    let dac = || AudioOutput::browser_only("dac");
    let shown = |e: &Engine| {
        let st = lock::read(&e.state);
        (st.output_mode, st.audio_device.clone())
    };
    let name = |n: &str| Some(n.to_string());

    let mut e = super::super::tests::preload_test_engine("src://local/next.wav");
    lock::write(&e.state).status = PlayStatus::Stopped;
    for (mode, device) in [(OutputMode::Browser, "dac"), (OutputMode::Cast, "cast:a")] {
        {
            let mut st = lock::write(&e.state);
            st.output_mode = mode;
            st.audio_device = name("cast:a");
        }
        e.outputs_asked.store(1, Ordering::SeqCst);
        e.adopt_output(dac(), name("dac"));
        assert_eq!(shown(&e), (mode, name(device)));
        e.handle_command(match mode {
            OutputMode::Cast => Command::SetCastOutput(name("a")),
            m => Command::SetOutputMode(m),
        });
        assert_eq!(shown(&e), (mode, name(device)));
        // nothing else was asked for: the DAC is the output again
        e.adopt_output(dac(), name("dac"));
        assert_eq!(shown(&e), (OutputMode::Local, name("dac")));
    }
}

#[test]
fn the_position_never_passes_the_length_of_the_track_1078() {
    assert_eq!(position_shown(44_100, 44_100, 9.02), 1.0);
    assert_eq!(position_shown(398_336, 44_100, 9.02), 9.02);
    assert_eq!(position_shown(88_200, 44_100, 0.0), 2.0, "a live stream");
}
