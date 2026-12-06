//! Tests for the `text_scale` appearance setting (#178, Nova parity:
//! Settings -> Accessibility -> Text size, applied as `--text-scale`
//! on `<html>` by the UI).

use auris_core::{AppearanceSettings, Settings, TEXT_SCALE_LEVELS};

#[test]
fn text_scale_default_is_default() {
    assert_eq!(AppearanceSettings::default().text_scale, "default");
    assert_eq!(Settings::default().appearance.text_scale, "default");
    Settings::default().validate().unwrap();
}

#[test]
fn text_scale_absent_in_old_json_falls_back_to_default() {
    // config.toml / JSON written before #178 has no `text_scale` key
    let json = r##"{
        "theme": "dark",
        "language": "fr",
        "accent": "#1ED760",
        "background": null,
        "theme_settings": {}
    }"##;
    let a: AppearanceSettings = serde_json::from_str(json).unwrap();
    assert_eq!(a.text_scale, "default");
}

#[test]
fn text_scale_json_roundtrip() {
    let a = AppearanceSettings {
        text_scale: "xlarge".into(),
        ..Default::default()
    };
    let json = serde_json::to_string(&a).unwrap();
    assert!(json.contains("\"text_scale\":\"xlarge\""), "tagged: {json}");
    let back: AppearanceSettings = serde_json::from_str(&json).unwrap();
    assert_eq!(back.text_scale, "xlarge");
}

#[test]
fn text_scale_validate_accepts_every_level() {
    for level in TEXT_SCALE_LEVELS {
        let mut s = Settings::default();
        s.appearance.text_scale = level.to_string();
        s.validate().unwrap();
    }
}

#[test]
fn text_scale_validate_rejects_unknown_values() {
    // note: surrounding whitespace is trimmed before the check (like theme/language)
    for bad in ["", "huge", "SMALL", "petit", "default2"] {
        let mut s = Settings::default();
        s.appearance.text_scale = bad.into();
        assert!(s.validate().is_err(), "{bad:?} devrait être refusé");
    }
}
