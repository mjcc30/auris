//! #737 — Spotify Connect source: serde defaults (bitrate 320 kbps,
//! alsa_device "default"), the `Source::spotify_settings` mapping and the
//! librespot validation boundaries. These tests kill the scoped mutants left
//! alive by the #737 merge (mutation score ratchet #258).

use auris_core::{Source, SourceKind, SpotifySettings};

#[test]
fn spotify_serde_defaults_737() {
    // Missing bitrate / alsa_device fall back to the librespot defaults.
    let src: Source = serde_json::from_str(
        r#"{"id":"sp","name":"Spotify","enabled":true,"kind":"spotify","device_name":"Salon"}"#,
    )
    .unwrap();
    match src.kind {
        SourceKind::Spotify {
            bitrate,
            alsa_device,
            ..
        } => {
            assert_eq!(bitrate, 320);
            assert_eq!(alsa_device, "default");
        }
        other => panic!("unexpected kind: {other:?}"),
    }
}

#[test]
fn spotify_settings_mapping_737() {
    // Non-default values must flow through `spotify_settings` unchanged.
    let src: Source = serde_json::from_str(
        r#"{"id":"sp","name":"Spotify","enabled":true,"kind":"spotify","device_name":"Salon","username":"u","password":"p","credentials_path":"/tmp/creds.json","bitrate":160,"backend":"rodio","alsa_device":"hw:0","cache_dir":"/tmp/cache"}"#,
    )
    .unwrap();
    let s = src
        .spotify_settings()
        .expect("spotify source yields settings");
    assert!(s.enabled);
    assert_eq!(s.device_name, "Salon");
    assert_eq!(s.username, "u");
    assert_eq!(s.password, "p");
    assert_eq!(s.credentials_path, "/tmp/creds.json");
    assert_eq!(s.bitrate, 160);
    assert_eq!(s.backend, "rodio");
    assert_eq!(s.alsa_device, "hw:0");
    assert_eq!(s.cache_dir, "/tmp/cache");

    // The enabled flag comes from the source, not the kind payload.
    let disabled: Source = serde_json::from_str(
        r#"{"id":"sp2","name":"Spotify","enabled":false,"kind":"spotify"}"#,
    )
    .unwrap();
    assert!(
        !disabled
            .spotify_settings()
            .expect("settings")
            .enabled
    );

    // A non-Spotify source yields None.
    let radio = Source::new_radio("RTL", "https://rtl.example.test/stream");
    assert!(radio.spotify_settings().is_none());
}

#[test]
fn spotify_validate_librespot_boundaries_737() {
    let mut s = SpotifySettings::default();
    assert!(s.validate_librespot().is_ok());
    // Exactly 64 chars passes, 65 is rejected (boundary of the `> 64` check).
    s.device_name = "x".repeat(64);
    assert!(s.validate_librespot().is_ok());
    s.device_name = "x".repeat(65);
    assert!(s.validate_librespot().is_err());
    // Bitrate must be one of 96 / 160 / 320.
    s.device_name = "Salon".into();
    s.bitrate = 200;
    assert!(s.validate_librespot().is_err());
    for bitrate in [96u16, 160, 320] {
        s.bitrate = bitrate;
        assert!(s.validate_librespot().is_ok());
    }
}
