use std::sync::Arc;

use auris_core::OutputMode;
use auris_sources::SourcesManager;

use super::PlayerEngine;

fn poison_rw<T: Send + Sync + 'static>(
    lock: &Arc<std::sync::RwLock<T>>,
    mutate: impl FnOnce(&mut T) + Send + 'static,
) {
    let cloned = Arc::clone(lock);
    let _ = std::thread::spawn(move || {
        let mut g = cloned.write().unwrap();
        mutate(&mut g);
        panic!("simulated poison");
    })
    .join();
    assert!(lock.is_poisoned());
}

fn poison_mutex<T: Send + 'static>(
    lock: &Arc<std::sync::Mutex<T>>,
    mutate: impl FnOnce(&mut T) + Send + 'static,
) {
    let cloned = Arc::clone(lock);
    let _ = std::thread::spawn(move || {
        let mut g = cloned.lock().unwrap();
        mutate(&mut g);
        panic!("simulated poison");
    })
    .join();
    assert!(lock.is_poisoned());
}

#[test]
fn player_state_verrou_empoisonne_reste_lisible_et_modifiable_613() {
    let sources = Arc::new(SourcesManager::new(vec![]).unwrap());
    let engine = PlayerEngine::start(sources, None, 42, false);

    poison_rw(&engine.state, |st| {
        st.volume = 63;
        st.muted = true;
    });

    let st = engine.state();
    assert_eq!(st.volume, 63);
    assert!(st.muted);

    engine.set_volume(75);
    engine.set_muted(false);
    engine.set_output_mode(OutputMode::Browser);
    let st2 = engine.state();
    assert_eq!(st2.volume, 75);
    assert!(!st2.muted);
    assert_eq!(st2.output_mode, OutputMode::Browser);
}

#[test]
fn autres_verrous_engine_empoisonnes_restent_lisibles_613() {
    let sources = Arc::new(SourcesManager::new(vec![]).unwrap());
    let engine = PlayerEngine::start(sources, None, 50, false);

    poison_mutex(&engine.bpm, |m| {
        m.insert("src://local/track.flac".into(), 124.5);
    });
    poison_rw(&engine.browser_spec, |s| {
        *s = Some((48_000, 2));
    });
    poison_rw(&engine.camilla_status, |c| {
        c.reachable = true;
    });
    poison_rw(&engine.loudness_lookup, |lk| {
        *lk = Some(Arc::new(|_| Some(0.75)));
    });

    assert_eq!(engine.bpm_of("src://local/track.flac"), Some(124.5));
    assert_eq!(engine.browser_spec(), Some((48_000, 2)));
    assert!(engine.camilla_status().reachable);
    assert_eq!(engine.loudness_gain("src://local/track.flac"), Some(0.75));
}
