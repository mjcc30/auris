//! Quality setting -> request parameters and formats.

use super::super::quality::*;
use super::*;

#[test]
fn quality_mapping() {
    assert_eq!(playback_quality("hires"), "HI_RES_LOSSLESS");
    assert_eq!(playback_quality("auto"), "HI_RES_LOSSLESS");
    assert_eq!(playback_quality("lossless"), "LOSSLESS");
    assert_eq!(playback_quality("low"), "LOW");
    assert_eq!(playback_quality("high"), "HIGH");
    assert_eq!(playback_quality(""), "LOSSLESS");
    match format_for_quality("LOSSLESS") {
        AudioFormat::Pcm {
            sample_rate, bits, ..
        } => {
            assert_eq!((sample_rate, bits), (44100, 16));
        }
        _ => panic!(),
    }
    match format_for_quality("LOW") {
        AudioFormat::Pcm {
            sample_rate, bits, ..
        } => {
            assert_eq!((sample_rate, bits), (44100, 16));
        }
        _ => panic!(),
    }
}

#[test]
fn immersive_audio_param_mapping() {
    // #290 — "auto" (best available) lets Atmos through when the track
    // has one; other qualities request the stereo stream.
    assert_eq!(immersive_audio_param("auto"), None);
    assert_eq!(immersive_audio_param(""), None); // empty defaults to auto
    assert_eq!(
        immersive_audio_param("lossless"),
        Some(("immersiveaudio", "false"))
    );
    assert_eq!(
        immersive_audio_param("hires"),
        Some(("immersiveaudio", "false"))
    );
    assert_eq!(
        immersive_audio_param("LOW"),
        Some(("immersiveaudio", "false"))
    );
}
