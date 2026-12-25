//! The MPD switch and its port in config.toml (#1087).

use std::path::PathBuf;

use auris_core::DEFAULT_MPD_PORT;

use super::*;

fn dir(tag: &str, toml: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("auris-mpd-{tag}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(dir.join("config.toml"), toml).unwrap();
    dir
}

fn load(dir: &Path) -> AppConfig {
    AppConfig::load(Some(dir.to_path_buf())).unwrap()
}

#[test]
fn an_update_keeps_mpd_as_it_was_1087() {
    for (toml, on, port) in [
        ("port = 3000\n", true, DEFAULT_MPD_PORT),
        ("mpd_port = 6601\n", true, 6601),
        ("mpd_port = 0\n", false, 0),
        (
            "mpd_port = 0\n[settings.network]\ndlna_renderer = false\n",
            false,
            0,
        ),
    ] {
        let dir = dir("update", toml);
        let cfg = load(&dir);
        assert_eq!(cfg.settings.network.mpd_server, on, "{toml}");
        assert_eq!(cfg.mpd_port, port, "{toml}");
        assert!(cfg.settings.network.subsonic_server, "{toml}");
        let _ = std::fs::remove_dir_all(&dir);
    }
}

#[test]
fn switched_off_keeps_the_port_for_older_versions_1087() {
    let dir = dir("off", "mpd_port = 6601\n");
    let mut settings = load(&dir).settings;
    settings.network.mpd_server = false;
    AppConfig::update(&dir, |c| c.set_settings(&settings)).unwrap();
    let cfg = load(&dir);
    assert!(!cfg.settings.network.mpd_server);
    assert_eq!(cfg.mpd_port, 6601);
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn switched_on_after_port_zero_writes_the_default_port_1087() {
    let dir = dir("on", "mpd_port = 0\n");
    let mut settings = load(&dir).settings;
    // another setting saved first: MPD stays off
    AppConfig::update(&dir, |c| c.set_settings(&settings)).unwrap();
    assert!(!load(&dir).settings.network.mpd_server);
    assert_eq!(load(&dir).mpd_port, 0);

    settings.network.mpd_server = true;
    AppConfig::update(&dir, |c| c.set_settings(&settings)).unwrap();
    let cfg = load(&dir);
    assert!(cfg.settings.network.mpd_server);
    assert_eq!(cfg.mpd_port, DEFAULT_MPD_PORT);
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn a_restore_says_when_its_port_switches_mpd_off_1087() {
    let dir = dir("restore", "port = 3000\n");
    assert!(AppConfig::restore_toml(&dir, b"mpd_port = 0\n").unwrap());
    assert!(!AppConfig::restore_toml(&dir, b"mpd_port = 6600\n").unwrap());
    let _ = std::fs::remove_dir_all(&dir);
}
