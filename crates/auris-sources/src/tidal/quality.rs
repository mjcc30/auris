//! Tidal quality setting and the audio format of each quality.

use auris_core::{AudioFormat, Codec};

/// Tidal quality requested according to the setting.
pub(super) fn playback_quality(quality: &str) -> &'static str {
    match quality.to_lowercase().as_str() {
        "low" => "LOW",
        "high" => "HIGH",
        "hires" | "auto" => "HI_RES_LOSSLESS",
        _ => "LOSSLESS",
    }
}

/// `immersiveaudio=false` asks Tidal for the plain stereo stream: without it,
/// playbackinfopostpaywall returns the Dolby Atmos stream at *every* quality
/// for tracks that have one. Only "auto" (best available) keeps Atmos when
/// available — #290.
pub(super) fn immersive_audio_param(quality: &str) -> Option<(&'static str, &'static str)> {
    match quality.to_lowercase().as_str() {
        "auto" | "" => None,
        _ => Some(("immersiveaudio", "false")),
    }
}

/// Approximate audio format according to the Tidal quality.
pub(super) fn format_for_quality(sound_quality: &str) -> AudioFormat {
    match sound_quality {
        // LOW / HIGH are AAC (64 / 320 kbps) — decoded to 44,1 kHz PCM.
        "LOW" | "HIGH" => AudioFormat::Pcm {
            sample_rate: 44100,
            bits: 16,
            channels: 2,
            codec: Some(Codec::Aac),
        },
        "LOSSLESS" => AudioFormat::Pcm {
            sample_rate: 44100,
            bits: 16,
            channels: 2,
            codec: Some(Codec::Flac),
        },
        // HI_RES / HI_RES_LOSSLESS: FLAC 24-bit up to 192 kHz (MQA included).
        _ => AudioFormat::Pcm {
            sample_rate: 192000,
            bits: 24,
            channels: 2,
            codec: Some(Codec::Flac),
        },
    }
}
