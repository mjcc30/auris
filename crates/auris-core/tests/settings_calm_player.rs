//! Tests for the `calm_player` appearance setting (#214, Calm Technology:
//! the player bar reduces itself after ~5 s of inactivity while playing).

use auris_core::{AppearanceSettings, Settings};

#[test]
fn calm_player_defaults_to_true() {
    assert!(AppearanceSettings::default().calm_player);
    assert!(Settings::default().appearance.calm_player);
    Settings::default().validate().unwrap();
}

#[test]
fn calm_player_absent_in_old_json_falls_back_to_true() {
    // JSON written before #214 has no `calm_player` key
    let a: AppearanceSettings = serde_json::from_str(
        r##"{
            "theme": "dark",
            "language": "fr",
            "accent": "#1ED760",
            "background": null,
            "theme_settings": {},
            "text_scale": "default"
        }"##,
    )
    .unwrap();
    assert!(a.calm_player);
}

#[test]
fn calm_player_json_roundtrip() {
    let a = AppearanceSettings {
        calm_player: false,
        ..Default::default()
    };
    let json = serde_json::to_string(&a).unwrap();
    assert!(json.contains("\"calm_player\":false"), "tagged: {json}");
    let back: AppearanceSettings = serde_json::from_str(&json).unwrap();
    assert!(!back.calm_player);
}
