//! Backward compatibility (#492): settings JSON written when the calm player
//! existed (#214) still contains `appearance.calm_player` — it must be parsed
//! and ignored, not rejected.

use auris_core::Settings;

#[test]
fn legacy_json_with_calm_player_key_still_parses() {
    let s: Settings = serde_json::from_str(
        r##"{
            "appearance": {
                "theme": "dark",
                "language": "fr",
                "accent": "#D4AF37",
                "background": null,
                "theme_settings": {},
                "text_scale": "default",
                "calm_player": false
            }
        }"##,
    )
    .unwrap();
    assert_eq!(s.appearance.theme, "dark");
    assert_eq!(s.appearance.text_scale, "default");
    s.validate().unwrap();
}

#[test]
fn playback_cache_setting_defaults_on_for_existing_configs() {
    let s: Settings = serde_json::from_str(r#"{"playback":{"gapless":true}}"#).unwrap();
    assert!(s.playback.stream_cache_enabled);
}
