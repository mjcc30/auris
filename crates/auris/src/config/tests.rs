use super::*;

fn tmp(tag: &str) -> PathBuf {
    let nanos = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap()
        .as_nanos();
    std::env::temp_dir().join(format!("auris-cfg-{tag}-{}-{nanos}", std::process::id()))
}

#[test]
fn defauts_sains() {
    let c = AppConfig::default();
    assert_eq!(c.port, 3000);
    assert_eq!(c.host, "0.0.0.0");
    assert_eq!(c.volume, 80);
    assert!(c.auto_update);
    assert_eq!(c.repo_owner, "mjcc30");
    assert_eq!(c.repo_name, "auris");
    // the channel: `channel_tests`
    assert!(c.sources.is_empty());
}

#[test]
fn save_puis_load_roundtrip() {
    let dir = tmp("rt");
    let mut c = AppConfig {
        data_dir: Some(dir.clone()),
        port: 8080,
        ..Default::default()
    };
    c.sources
        .push(auris_core::Source::new_local("nas", "/mnt/nas"));
    c.audio_device = Some("Casque (iBasso DC03 Pro)".to_string());
    c.output_mode = Some("local".to_string());
    c.save().unwrap();
    assert!(dir.join("config.toml").exists());

    let loaded = AppConfig::load(Some(dir.clone())).unwrap();
    assert_eq!(loaded.port, 8080);
    assert_eq!(loaded.sources.len(), 1);
    assert_eq!(
        loaded.audio_device.as_deref(),
        Some("Casque (iBasso DC03 Pro)")
    );
    assert_eq!(loaded.output_mode.as_deref(), Some("local"));
    assert!(matches!(
        &loaded.sources[0].kind,
        auris_core::SourceKind::Local { path } if path == "/mnt/nas"
    ));
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn save_interrompu_garde_l_ancien_fichier_597() {
    let dir = tmp("atomic");
    let mut c = AppConfig {
        data_dir: Some(dir.clone()),
        ..Default::default()
    };
    c.save().unwrap();
    // a hard link sees any in-place write: what an interrupted save would truncate
    let old = dir.join("old.toml");
    std::fs::hard_link(c.config_path(), &old).unwrap();
    let before = std::fs::read(&old).unwrap();
    c.port = 8080;
    c.save().unwrap();
    assert!(
        std::fs::read(&old).unwrap() == before,
        "old file rewritten in place"
    );
    assert_eq!(AppConfig::load(Some(dir.clone())).unwrap().port, 8080);
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn fichier_illisible_jamais_ecrase_598() {
    let dir = tmp("broken");
    std::fs::create_dir_all(&dir).unwrap();
    let path = dir.join("config.toml");
    let canary = "s3cr";
    let truncated = format!("port = 3000\n[[sources]]\n{} = \"{canary}", "password");
    // truncated mid-string, emptied by a power cut, not UTF-8
    for broken in [truncated.as_bytes(), b"", b"\xff\xfe"] {
        std::fs::write(&path, broken).unwrap();
        let err = AppConfig::load(Some(dir.clone())).unwrap_err();
        let msg = format!("{err:#}");
        assert!(msg.contains("config.toml"), "{msg}");
        // no excerpt of the file in logs: it may hold passwords
        assert!(!msg.contains(canary), "{msg}");
        assert!(AppConfig::update(&dir, |c| c.volume = 1).is_err());
        assert_eq!(std::fs::read(&path).unwrap(), broken);
    }
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn update_ecrit_le_fichier_lu_598() {
    let dir = tmp("update-dir");
    let other = tmp("update-other");
    std::fs::create_dir_all(&dir).unwrap();
    let path = dir.join("config.toml");
    // a config restored from another machine may name another data_dir
    let line = format!("data_dir = '{}'\n", other.display());
    std::fs::write(&path, line).unwrap();
    AppConfig::update(&dir, |c| c.volume = 1).unwrap();
    let raw = std::fs::read_to_string(&path).unwrap();
    assert!(raw.contains("volume = 1"), "{raw}");
    assert!(!other.join("config.toml").exists());
    let loaded = AppConfig::load(Some(dir.clone())).unwrap();
    assert_eq!(loaded.data_dir, Some(other.clone()));
    let _ = std::fs::remove_dir_all(&dir);
    let _ = std::fs::remove_dir_all(&other);
}

#[test]
fn sortie_surchargee_non_persistee_598() {
    let mut c = AppConfig {
        audio_device: Some("file".into()),
        ..Default::default()
    };
    let local = auris_core::OutputMode::Local;
    c.set_output(Some("env".into()), local, Some("env"));
    assert_eq!(c.audio_device.as_deref(), Some("file"));
    c.set_output(Some("chosen".into()), local, Some("env"));
    assert_eq!(c.audio_device.as_deref(), Some("chosen"));
    c.set_output(None, local, None);
    assert_eq!(c.audio_device, None);
}

#[test]
fn mises_a_jour_concurrentes_aucune_perdue_599() {
    use std::sync::atomic::{AtomicBool, Ordering};
    use std::sync::{Arc, mpsc};
    use std::time::Duration;

    let dir = tmp("concurrent");
    std::fs::create_dir_all(&dir).unwrap();
    AppConfig::update(&dir, |_| {}).unwrap();

    let (entered_tx, entered_rx) = mpsc::channel();
    let (proceed_tx, proceed_rx) = mpsc::channel();
    let (t2_done_tx, t2_done_rx) = mpsc::channel();
    let t2_started = Arc::new(AtomicBool::new(false));

    let d1 = dir.clone();
    let h1 = std::thread::spawn(move || {
        AppConfig::update(&d1, |c| {
            entered_tx.send(()).unwrap();
            proceed_rx.recv().unwrap();
            c.volume = 42;
        })
        .unwrap();
    });

    entered_rx.recv().unwrap();

    let d2 = dir.clone();
    let started2 = t2_started.clone();
    let h2 = std::thread::spawn(move || {
        started2.store(true, Ordering::SeqCst);
        AppConfig::update(&d2, |c| {
            c.port = 9999;
            t2_done_tx.send(()).unwrap();
        })
        .unwrap();
    });

    while !t2_started.load(Ordering::SeqCst) {
        std::thread::yield_now();
    }
    std::thread::sleep(Duration::from_millis(30));
    assert!(
        t2_done_rx.try_recv().is_err(),
        "second concurrent update must wait for the first to finish saving"
    );
    proceed_tx.send(()).unwrap();

    h1.join().unwrap();
    h2.join().unwrap();

    let loaded = AppConfig::load(Some(dir.clone())).unwrap();
    assert_eq!(loaded.volume, 42);
    assert_eq!(loaded.port, 9999);

    // Simulate all four persistence sinks racing concurrently on the same config.toml.
    let s1 = std::thread::spawn({
        let d = dir.clone();
        move || {
            AppConfig::update(&d, |c| {
                c.sources.push(Source::new_local("s1", "/tmp/s1"));
            })
            .unwrap();
        }
    });
    let s2 = std::thread::spawn({
        let d = dir.clone();
        move || {
            AppConfig::update(&d, |c| c.settings.system.device_name = "Salon".into()).unwrap();
        }
    });
    let s3 = std::thread::spawn({
        let d = dir.clone();
        move || {
            AppConfig::update(&d, |c| {
                c.set_output(Some("DAC".into()), OutputMode::Local, None);
            })
            .unwrap();
        }
    });
    let s4 = std::thread::spawn({
        let d = dir.clone();
        move || {
            AppConfig::update(&d, |c| c.audio_exclusive = false).unwrap();
        }
    });
    for h in [s1, s2, s3, s4] {
        h.join().unwrap();
    }
    let final_cfg = AppConfig::load(Some(dir.clone())).unwrap();
    assert_eq!(final_cfg.sources.len(), 1);
    assert_eq!(final_cfg.settings.system.device_name, "Salon");
    assert_eq!(final_cfg.audio_device.as_deref(), Some("DAC"));
    assert!(!final_cfg.audio_exclusive);
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn power_control_actif_par_defaut_534() {
    // #534: reboot/shutdown from the UI enabled out of the box
    assert!(AppConfig::default().power_control);
    // an existing config.toml without the key gets the new default too
    let parsed: AppConfig = toml::from_str("").unwrap();
    assert!(parsed.power_control);
    // explicit opt-out is still respected
    let off: AppConfig = toml::from_str("power_control = false").unwrap();
    assert!(!off.power_control);
}

/// #1195: a file written by an earlier Auris (toml 0.8), with keys we do not
/// know: those are ignored, and dropped by a save.
#[test]
fn fichier_ecrit_par_toml_08_relu_a_l_identique_1195() {
    let dir = tmp("toml08");
    std::fs::create_dir_all(&dir).unwrap();
    let old = r#"port = 8080
audio_device = "Enceintes d'été (Réalisation « Audio »)"
cle_inconnue = "é"

[[sources]]
id = "nas"
name = "Musique d'Élodie \"à trier\""
kind = "local"
path = 'D:\Musique\Éléments'
enabled = true
cle_inconnue = 1

[settings.playback]
max_volume = 70
"#;
    std::fs::write(dir.join("config.toml"), old).unwrap();

    let check = |c: &AppConfig| {
        assert_eq!(c.port, 8080);
        assert_eq!(c.settings.playback.max_volume, 70);
        assert_eq!(
            c.audio_device.as_deref(),
            Some("Enceintes d'été (Réalisation « Audio »)")
        );
        assert_eq!(c.sources.len(), 1);
        assert_eq!(c.sources[0].name, "Musique d'Élodie \"à trier\"");
        assert!(matches!(
            &c.sources[0].kind,
            auris_core::SourceKind::Local { path } if path == r"D:\Musique\Éléments"
        ));
    };
    let loaded = AppConfig::load(Some(dir.clone())).unwrap();
    check(&loaded);
    assert_eq!(
        std::fs::read_to_string(dir.join("config.toml")).unwrap(),
        old
    );
    AppConfig::update(&dir, |_| {}).unwrap();
    check(&AppConfig::load(Some(dir.clone())).unwrap());
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn load_sans_fichier_et_env() {
    let _env = TEST_ENV.write().unwrap_or_else(|e| e.into_inner());
    // single test: env vars are shared between parallel tests
    let dir = tmp("empty");
    let c = AppConfig::load(Some(dir.clone())).unwrap();
    assert_eq!(c.port, 3000);
    assert_eq!(c.resolve_data_dir(), dir);

    // #598: env overrides live in memory only, never in the file
    unsafe { std::env::set_var("AURIS_PORT", "4321") };
    AppConfig::update(&dir, |c| c.volume = 10).unwrap();
    let mut c = AppConfig::load(Some(dir.clone())).unwrap();
    c.apply_env();
    unsafe { std::env::remove_var("AURIS_PORT") };
    assert_eq!(c.port, 4321);
    let raw = std::fs::read_to_string(dir.join("config.toml")).unwrap();
    assert!(raw.contains("port = 3000"), "{raw}");
    assert!(!raw.contains("data_dir"), "{raw}");
    let _ = std::fs::remove_dir_all(&dir);

    let dir2 = tmp("env");
    unsafe { std::env::set_var("AURIS_DATA_DIR", &dir2) };
    let c = AppConfig::default();
    assert_eq!(c.resolve_data_dir(), dir2);
    unsafe { std::env::remove_var("AURIS_DATA_DIR") };
}

#[test]
fn restore_toml_valide_atomique_bak_et_verrou_702() {
    use std::sync::atomic::{AtomicBool, Ordering};
    use std::sync::{Arc, mpsc};
    use std::time::Duration;

    let dir = tmp("restore702");
    std::fs::create_dir_all(&dir).unwrap();
    let cfg_path = dir.join("config.toml");
    let initial = b"port = 3000\nvolume = 42\n";
    std::fs::write(&cfg_path, initial).unwrap();

    // 1. Invalid TOML, empty, or non-UTF-8 -> rejected without modifying config.toml or creating .bak.
    let canary = "fixture-secret-canary";
    let broken_toml = format!("port = 3000\n[[sources]]\n{} = \"{canary}", "pass");
    for bad in [
        broken_toml.as_bytes(),
        b"".as_slice(),
        b"   \n".as_slice(),
        b"\xff\xfe".as_slice(),
    ] {
        let err = AppConfig::restore_toml(&dir, bad).unwrap_err();
        let msg = format!("{err:#}");
        assert!(
            !msg.contains(canary),
            "error must not leak faulty line: {msg}"
        );
        assert_eq!(std::fs::read(&cfg_path).unwrap(), initial);
        assert!(!dir.join("config.toml.bak").exists());
    }

    // 2. Valid TOML -> atomic replacement (hard link keeps old content) + .bak copy.
    let old_link = dir.join("old.toml");
    std::fs::hard_link(&cfg_path, &old_link).unwrap();
    let restored_bytes = b"port = 4000\nvolume = 77\n";
    AppConfig::restore_toml(&dir, restored_bytes).unwrap();
    assert_eq!(
        std::fs::read(&old_link).unwrap(),
        initial,
        "restore_toml must write atomically, not in place"
    );
    assert_eq!(std::fs::read(dir.join("config.toml.bak")).unwrap(), initial);
    let loaded = AppConfig::load(Some(dir.clone())).unwrap();
    assert_eq!(loaded.port, 4000);
    assert_eq!(loaded.volume, 77);

    // 3. Failing .bak copy aborts and leaves config.toml intact.
    std::fs::remove_file(dir.join("config.toml.bak")).unwrap();
    std::fs::create_dir_all(dir.join("config.toml.bak")).unwrap();
    assert!(AppConfig::restore_toml(&dir, b"port = 5000\nvolume = 10\n").is_err());
    let still = AppConfig::load(Some(dir.clone())).unwrap();
    assert_eq!(still.port, 4000);
    assert_eq!(still.volume, 77);
    std::fs::remove_dir_all(dir.join("config.toml.bak")).unwrap();

    // 4. Shared mutex with AppConfig::update (#599): restore_toml waits for an active update.
    let (entered_tx, entered_rx) = mpsc::channel();
    let (proceed_tx, proceed_rx) = mpsc::channel();
    let (restore_done_tx, restore_done_rx) = mpsc::channel();
    let restore_started = Arc::new(AtomicBool::new(false));

    let d1 = dir.clone();
    let h1 = std::thread::spawn(move || {
        AppConfig::update(&d1, |c| {
            entered_tx.send(()).unwrap();
            proceed_rx.recv().unwrap();
            c.volume = 11;
        })
        .unwrap();
    });
    entered_rx.recv().unwrap();

    let d2 = dir.clone();
    let started2 = restore_started.clone();
    let h2 = std::thread::spawn(move || {
        started2.store(true, Ordering::SeqCst);
        AppConfig::restore_toml(&d2, b"port = 6000\nvolume = 88\n").unwrap();
        restore_done_tx.send(()).unwrap();
    });

    while !restore_started.load(Ordering::SeqCst) {
        std::thread::yield_now();
    }
    std::thread::sleep(Duration::from_millis(30));
    assert!(
        restore_done_rx.try_recv().is_err(),
        "restore_toml must wait for an in-flight AppConfig::update"
    );
    proceed_tx.send(()).unwrap();
    h1.join().unwrap();
    h2.join().unwrap();

    // After update(volume=11) finished, restore_toml copied volume=11 to .bak and wrote volume=88.
    let final_cfg = AppConfig::load(Some(dir.clone())).unwrap();
    assert_eq!(final_cfg.port, 6000);
    assert_eq!(final_cfg.volume, 88);
    let bak = std::fs::read_to_string(dir.join("config.toml.bak")).unwrap();
    assert!(
        bak.contains("volume = 11"),
        "expected volume=11 in .bak, got: {bak}"
    );

    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn spotify_settings_migrent_vers_une_source_737() {
    let dir = tmp("spotify-migrate");
    std::fs::create_dir_all(&dir).unwrap();
    let path = dir.join("config.toml");
    // A config.toml from before #737, with a configured [settings.spotify] section.
    let toml = r#"
port = 3000

[settings.spotify]
enabled = true
device_name = "Salon"
username = "user@example.com"
password = "secret"
bitrate = 160
backend = "alsa"
alsa_device = "hw:0,0"
cache_dir = "/tmp/spotify-cache"
"#;
    std::fs::write(&path, toml).unwrap();

    let loaded = AppConfig::load(Some(dir.clone())).unwrap();

    // The Spotify settings became a source.
    assert_eq!(loaded.sources.len(), 1, "expected one migrated source");
    let src = &loaded.sources[0];
    assert_eq!(src.name, "Spotify Connect");
    assert!(src.enabled);
    match &src.kind {
        auris_core::SourceKind::Spotify {
            device_name,
            username,
            password,
            credentials_path,
            bitrate,
            backend,
            alsa_device,
            cache_dir,
        } => {
            assert_eq!(device_name, "Salon");
            assert_eq!(username, "user@example.com");
            assert_eq!(password, "secret");
            assert_eq!(credentials_path, "");
            assert_eq!(*bitrate, 160);
            assert_eq!(backend, "alsa");
            assert_eq!(alsa_device, "hw:0,0");
            assert_eq!(cache_dir, "/tmp/spotify-cache");
        }
        other => panic!("expected SourceKind::Spotify, got {other:?}"),
    }

    // The [settings.spotify] section is reset to defaults (no double migration).
    assert!(!loaded.settings.spotify.enabled);
    assert!(loaded.settings.spotify.username.is_empty());
    assert!(loaded.settings.spotify.password.is_empty());

    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn spotify_settings_vides_ne_migrent_pas_737() {
    let dir = tmp("spotify-empty");
    std::fs::create_dir_all(&dir).unwrap();
    let path = dir.join("config.toml");
    // Default Spotify settings (never configured): nothing to migrate.
    let toml = r#"
port = 3000

[settings.spotify]
enabled = false
"#;
    std::fs::write(&path, toml).unwrap();

    let loaded = AppConfig::load(Some(dir.clone())).unwrap();
    assert!(
        loaded.sources.is_empty(),
        "default Spotify settings must not create a source"
    );

    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn spotify_migration_preserve_les_autres_sources_737() {
    let dir = tmp("spotify-preserve");
    std::fs::create_dir_all(&dir).unwrap();
    let path = dir.join("config.toml");
    let toml = r#"
port = 3000

[[sources]]
id = "nas"
name = "NAS"
enabled = true
kind = "local"
path = "/mnt/nas"

[settings.spotify]
enabled = true
username = "user@example.com"
password = "secret"
"#;
    std::fs::write(&path, toml).unwrap();

    let loaded = AppConfig::load(Some(dir.clone())).unwrap();
    assert_eq!(loaded.sources.len(), 2, "NAS + migrated Spotify");
    assert!(
        loaded.sources.iter().any(
            |s| matches!(&s.kind, auris_core::SourceKind::Local { path } if path == "/mnt/nas")
        ),
        "existing NAS source must be preserved"
    );
    assert!(
        loaded
            .sources
            .iter()
            .any(|s| matches!(&s.kind, auris_core::SourceKind::Spotify { .. })),
        "Spotify source must be created"
    );

    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn spotify_migration_fusionne_dans_la_source_existante_737() {
    let dir = tmp("spotify-merge");
    std::fs::create_dir_all(&dir).unwrap();
    let path = dir.join("config.toml");
    // A Spotify source already exists (created in Sources) with empty
    // credentials, and the legacy [settings.spotify] section is configured:
    // the credentials must be merged into the source, not dropped silently.
    let toml = r#"
port = 3000

[[sources]]
id = "spotify"
name = "Spotify Connect"
enabled = true
kind = "spotify"

[settings.spotify]
enabled = true
username = "user@example.com"
password = "secret"
bitrate = 160
alsa_device = "hw:0,0"
"#;
    std::fs::write(&path, toml).unwrap();

    let loaded = AppConfig::load(Some(dir.clone())).unwrap();

    assert_eq!(loaded.sources.len(), 1, "no second Spotify source");
    match &loaded.sources[0].kind {
        auris_core::SourceKind::Spotify {
            username,
            password,
            bitrate,
            alsa_device,
            ..
        } => {
            assert_eq!(username, "user@example.com", "legacy username merged");
            assert_eq!(password, "secret", "legacy password merged");
            assert_eq!(*bitrate, 160, "legacy bitrate merged (source at default)");
            assert_eq!(alsa_device, "hw:0,0", "legacy alsa_device merged");
        }
        other => panic!("expected SourceKind::Spotify, got {other:?}"),
    }
    // The legacy section is reset once merged (no double migration).
    assert!(loaded.settings.spotify.username.is_empty());
    assert!(loaded.settings.spotify.password.is_empty());

    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn spotify_migration_conserve_les_valeurs_de_la_source_737() {
    let dir = tmp("spotify-merge-conflict");
    std::fs::create_dir_all(&dir).unwrap();
    let path = dir.join("config.toml");
    // Both sides set different values: the source (canonical since #737)
    // wins, the legacy section is still reset — the conflict is logged.
    let toml = r#"
port = 3000

[[sources]]
id = "spotify"
name = "Spotify Connect"
enabled = true
kind = "spotify"
username = "source-user"
password = "source-pass"
bitrate = 96

[settings.spotify]
enabled = true
username = "legacy-user"
password = "legacy-pass"
bitrate = 160
"#;
    std::fs::write(&path, toml).unwrap();

    let loaded = AppConfig::load(Some(dir.clone())).unwrap();

    assert_eq!(loaded.sources.len(), 1);
    match &loaded.sources[0].kind {
        auris_core::SourceKind::Spotify {
            username,
            password,
            bitrate,
            ..
        } => {
            assert_eq!(username, "source-user", "source wins on conflict");
            assert_eq!(password, "source-pass", "source wins on conflict");
            assert_eq!(*bitrate, 96, "source wins on conflict");
        }
        other => panic!("expected SourceKind::Spotify, got {other:?}"),
    }
    assert!(loaded.settings.spotify.username.is_empty());

    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn spotify_migration_evite_la_collision_d_id_737() {
    let dir = tmp("spotify-id-collision");
    std::fs::create_dir_all(&dir).unwrap();
    let path = dir.join("config.toml");
    // A source of another kind already owns the id "spotify", and the legacy
    // [settings.spotify] section is configured: the migrated source must get
    // a distinct id (same rule as the UI's uniqueId), otherwise
    // SourcesManager::with_data_dir dedups by id (last wins) and the existing
    // source is silently dropped.
    let root = dir.to_string_lossy().replace('\\', "/");
    let toml = format!(
        r#"
port = 3000

[[sources]]
id = "spotify"
name = "Dossier local"
enabled = true
kind = "local"
path = "{root}"

[settings.spotify]
enabled = true
username = "user@example.com"
password = "secret"
"#
    );
    std::fs::write(&path, toml).unwrap();

    let loaded = AppConfig::load(Some(dir.clone())).unwrap();

    assert_eq!(loaded.sources.len(), 2, "local + migrated Spotify");
    let local = loaded
        .sources
        .iter()
        .find(|s| matches!(&s.kind, auris_core::SourceKind::Local { .. }))
        .expect("local source preserved");
    assert_eq!(local.id, "spotify");
    let spotify = loaded
        .sources
        .iter()
        .find(|s| matches!(&s.kind, auris_core::SourceKind::Spotify { .. }))
        .expect("Spotify source migrated");
    assert_ne!(
        spotify.id, "spotify",
        "migrated source must not reuse the id of the local source"
    );

    // Both sources survive SourcesManager::with_data_dir (dedup by id).
    let mgr =
        auris_sources::SourcesManager::with_data_dir(loaded.sources.clone(), Some(dir.clone()))
            .unwrap();
    let listed = mgr.list();
    let listed_ids: Vec<&str> = listed.iter().map(|s| s.id.as_str()).collect();
    assert_eq!(listed.len(), 2, "both sources listed, got {listed_ids:?}");
    assert!(listed_ids.contains(&"spotify"));
    assert!(listed_ids.contains(&spotify.id.as_str()));

    let _ = std::fs::remove_dir_all(&dir);
}
