//! Playback settings: volume, gapless/crossfade, DSD mode, equalizer,
//! loudness, karaoke and automix.

use serde::{Deserialize, Serialize};

/// Volume curve (like Volumio: "Natural (Logarithmic)" vs linear).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "lowercase")]
pub enum VolumeCurve {
    /// Logarithmic: gain = (v/100)^2 — natural perception.
    #[default]
    Logarithmic,
    /// Linear: gain = v/100.
    Linear,
}

/// Volume mode.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "lowercase")]
pub enum VolumeMode {
    /// Software volume (f32) applied in the callback — current default.
    #[default]
    Software,
    /// Bit-perfect: no processing, gain = 1.0, volume goes through the DAC/amp.
    Disabled,
}

/// Playback mode for DSD files (DSF/DFF).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "lowercase")]
pub enum DsdMode {
    /// DSD over PCM 24-bit to a DoP-compatible DAC.
    #[default]
    Dop,
    /// DSD converted to PCM (high frequency) — useful without a DoP DAC.
    Pcm,
    /// Raw DSD (`DSD_U32_BE`/`_LE`) on the ALSA `hw:` device, up to DSD512
    /// (Linux). Falls back to DoP (<= DSD256), then PCM, with a message.
    Native,
}

/// Frequencies of the parametric equalizer bands (ISO octaves, 10 bands).
pub const EQ_BAND_FREQS: [u32; 10] = [31, 62, 125, 250, 500, 1000, 2000, 4000, 8000, 16000];

/// Gain bound of an EQ band (±20 dB).
pub const EQ_MAX_GAIN_DB: f32 = 20.0;

/// One band of the parametric equalizer.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct EqBand {
    pub freq_hz: u32,
    /// Gain in dB, between -20 and +20.
    pub gain_db: f32,
}

/// Parametric equalizer settings (10 bands by default, gain 0 = flat).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct EqSettings {
    pub enabled: bool,
    pub bands: Vec<EqBand>,
}

impl Default for EqSettings {
    fn default() -> Self {
        EqSettings {
            enabled: false,
            bands: EQ_BAND_FREQS
                .iter()
                .map(|&freq_hz| EqBand {
                    freq_hz,
                    gain_db: 0.0,
                })
                .collect(),
        }
    }
}

/// Playback settings.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct PlaybackSettings {
    pub volume_curve: VolumeCurve,
    /// Maximum allowed volume (0-100). The current volume is capped by this value.
    pub max_volume: u8,
    pub volume_mode: VolumeMode,
    /// Gapless playback between tracks of the same format.
    pub gapless: bool,
    /// Cache Internet Archive tracks progressively on disk.
    pub stream_cache_enabled: bool,
    /// Crossfade between two tracks, in seconds (0 = direct,
    /// max 12). Only between tracks of the same format (sample rate/channels).
    pub crossfade_secs: f64,
    /// Resampling allowed (false = bit-perfect, no resampling).
    pub resampling: bool,
    pub dsd_mode: DsdMode,
    /// Sleep timer: after N minutes of playback, automatic pause.
    /// `None` = disabled (one-shot: must be set again each time).
    pub sleep_timer: Option<u32>,
    /// Wake-up time "HH:MM" (local time): resumes playback. `None` = disabled.
    pub wake_time: Option<String>,
    /// Parametric equalizer applied to the PCM stream (local DAC and "Play here").
    pub eq: EqSettings,
    /// Volume normalization via integrated R128 loudness (static gain per
    /// track, measured during library analysis). false = no gain (#37).
    pub loudness: bool,
    /// Loudness target in LUFS (streaming -14, EBU R128 broadcast -23).
    pub loudness_target_lufs: f64,
    /// Automatically skips AI-detected tracks (AI badge, #122).
    #[serde(default)]
    pub skip_ai: bool,
    /// "Sing" karaoke mode (#119): attenuates the center channel (lead vocals)
    /// via local mid/side DSP. false = bit-exact bypass, no processing.
    #[serde(default)]
    pub karaoke: bool,
    /// Vocal reduction intensity, 0–100 % (default 70).
    #[serde(default = "default_karaoke_intensity")]
    pub karaoke_intensity: u8,
    /// Beat-matched automix (#121): crossfade aligned on the beat (BPM
    /// of both tracks) + slight tempo stretch (< 5 %) of the next track.
    /// false = no processing, bit-perfect.
    #[serde(default)]
    pub automix: bool,
    /// Maximum Automix fade duration in seconds (0–12, default 8).
    #[serde(default = "default_automix_max_secs")]
    pub automix_max_secs: u8,
    /// Track that cannot be opened: stop (default) or skip to the next
    /// one with a minimal delay between skips (#832).
    pub on_unresolvable: UnresolvableAction,
}

fn default_karaoke_intensity() -> u8 {
    70
}

fn default_automix_max_secs() -> u8 {
    8
}

impl Default for PlaybackSettings {
    fn default() -> Self {
        PlaybackSettings {
            volume_curve: VolumeCurve::Logarithmic,
            max_volume: 100,
            volume_mode: VolumeMode::Software,
            gapless: true,
            stream_cache_enabled: true,
            crossfade_secs: 0.0,
            resampling: false,
            dsd_mode: DsdMode::Dop,
            sleep_timer: None,
            wake_time: None,
            eq: EqSettings::default(),
            loudness: false,
            loudness_target_lufs: -14.0,
            skip_ai: false,
            karaoke: false,
            karaoke_intensity: default_karaoke_intensity(),
            automix: false,
            automix_max_secs: default_automix_max_secs(),
            on_unresolvable: UnresolvableAction::Stop,
        }
    }
}

/// What the engine does when a queued track cannot be opened (no playable
/// copy, YouTube bot-check, source down…), #832.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "lowercase")]
pub enum UnresolvableAction {
    /// Stop playback on that track with an error message.
    #[default]
    Stop,
    /// Go on with the next track, never faster than one skip every few
    /// seconds: a burst of resolutions trips YouTube's rate limit.
    Skip,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn on_unresolvable_defaults_to_stop_832() {
        assert_eq!(
            PlaybackSettings::default().on_unresolvable,
            UnresolvableAction::Stop
        );
        // a config saved before #832 has no such key: it stops too
        let p: PlaybackSettings = serde_json::from_str(r#"{"gapless":true}"#).unwrap();
        assert_eq!(p.on_unresolvable, UnresolvableAction::Stop);
    }

    #[test]
    fn on_unresolvable_round_trips_in_lowercase_832() {
        let p: PlaybackSettings = serde_json::from_str(r#"{"on_unresolvable":"skip"}"#).unwrap();
        assert_eq!(p.on_unresolvable, UnresolvableAction::Skip);
        let json = serde_json::to_string(&PlaybackSettings::default()).unwrap();
        assert!(json.contains(r#""on_unresolvable":"stop""#), "{json}");
        assert!(
            serde_json::from_str::<PlaybackSettings>(r#"{"on_unresolvable":"retry"}"#).is_err()
        );
    }
}
