//! The ReplayGain tags of a file (#1090).

use auris_core::ReplayGain;
use symphonia::core::meta::{StandardTag, Tag};

/// `R128_*` gains aim at -23 LUFS (RFC 7845), ReplayGain at -18.
const R128_TO_REPLAY_GAIN: f64 = 5.0;

/// Reads `tag` if it is a gain or a peak.
pub(crate) fn read_tag(gains: &mut Option<ReplayGain>, tag: &Tag) {
    // the raw key of an ID3 or iTunes tag is not the name of the gain
    match &tag.std {
        Some(StandardTag::ReplayGainTrackGain(v)) => read(gains, "REPLAYGAIN_TRACK_GAIN", v),
        Some(StandardTag::ReplayGainAlbumGain(v)) => read(gains, "REPLAYGAIN_ALBUM_GAIN", v),
        Some(StandardTag::ReplayGainTrackPeak(v)) => read(gains, "REPLAYGAIN_TRACK_PEAK", v),
        Some(StandardTag::ReplayGainAlbumPeak(v)) => read(gains, "REPLAYGAIN_ALBUM_PEAK", v),
        _ => read(gains, &tag.raw.key, &tag.raw.value.to_string()),
    }
}

/// `gains` stays `None` until a tag has a value that makes sense. A
/// `REPLAYGAIN_*` gain wins over `R128_*`, whichever comes first.
pub(crate) fn read(gains: &mut Option<ReplayGain>, key: &str, value: &str) {
    let mut g = gains.unwrap_or_default();
    match key.to_ascii_uppercase().as_str() {
        "REPLAYGAIN_TRACK_GAIN" => g.track_gain = decibels(value).or(g.track_gain),
        "REPLAYGAIN_ALBUM_GAIN" => g.album_gain = decibels(value).or(g.album_gain),
        "REPLAYGAIN_TRACK_PEAK" => g.track_peak = peak(value).or(g.track_peak),
        "REPLAYGAIN_ALBUM_PEAK" => g.album_peak = peak(value).or(g.album_peak),
        "R128_TRACK_GAIN" => g.track_gain = g.track_gain.or_else(|| r128(value)),
        "R128_ALBUM_GAIN" => g.album_gain = g.album_gain.or_else(|| r128(value)),
        _ => return,
    }
    if g != ReplayGain::default() {
        *gains = Some(g);
    }
}

fn number(value: &str) -> Option<f64> {
    value.trim().parse().ok().filter(|n: &f64| n.is_finite())
}

/// `-7.32 dB`, the unit being optional.
fn decibels(value: &str) -> Option<f64> {
    number(value.trim().trim_end_matches(['d', 'D', 'b', 'B']))
}

fn peak(value: &str) -> Option<f64> {
    number(value).filter(|n| *n >= 0.0)
}

/// A 16-bit integer, in 1/256 dB.
fn r128(value: &str) -> Option<f64> {
    let steps: i16 = value.trim().parse().ok()?;
    Some(f64::from(steps) / 256.0 + R128_TO_REPLAY_GAIN)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn gains(tags: &[(&str, &str)]) -> Option<ReplayGain> {
        let mut gains = None;
        for (key, value) in tags {
            read(&mut gains, key, value);
        }
        gains
    }

    #[test]
    fn the_four_tags_are_read_in_any_case() {
        let all = [
            ("replaygain_track_gain", "-7.32 dB"),
            ("REPLAYGAIN_ALBUM_GAIN", "+1.50 dB"),
            ("ReplayGain_Track_Peak", "0.988547"),
            ("REPLAYGAIN_ALBUM_PEAK", "1.012345"),
        ];
        let want = ReplayGain {
            track_gain: Some(-7.32),
            album_gain: Some(1.5),
            track_peak: Some(0.988547),
            album_peak: Some(1.012345),
        };
        assert_eq!(gains(&all), Some(want));
    }

    #[test]
    fn a_gain_is_a_number_with_or_without_its_unit() {
        for (value, want) in [
            ("-7.32 dB", Some(-7.32)),
            (" -7.32dB ", Some(-7.32)),
            ("-7.32 db", Some(-7.32)),
            ("-7.32", Some(-7.32)),
            ("0", Some(0.0)),
            ("", None),
            ("dB", None),
            ("-7,32 dB", None),
            ("nan", None),
            ("-inf dB", None),
        ] {
            assert_eq!(decibels(value), want, "{value:?}");
        }
        assert_eq!(peak("0"), Some(0.0));
        assert_eq!(peak("-0.5"), None);
    }

    #[test]
    fn r128_is_moved_to_the_level_of_replay_gain() {
        for (value, want) in [
            ("0", Some(5.0)),
            ("-1280", Some(0.0)),
            ("256", Some(6.0)),
            ("-3154", Some(-7.320_312_5)),
            ("-3154.5", None),
            ("40000", None),
            ("", None),
        ] {
            assert_eq!(r128(value), want, "{value:?}");
        }
    }

    #[test]
    fn replay_gain_wins_over_r128() {
        let (rg, r128) = (
            ("REPLAYGAIN_TRACK_GAIN", "-3 dB"),
            ("R128_TRACK_GAIN", "256"),
        );
        for tags in [[rg, r128], [r128, rg]] {
            assert_eq!(gains(&tags).unwrap().track_gain, Some(-3.0), "{tags:?}");
        }
        let bad = ("REPLAYGAIN_ALBUM_GAIN", "loud");
        let g = gains(&[("R128_ALBUM_GAIN", "256"), bad]).unwrap();
        assert_eq!((g.album_gain, g.track_gain), (Some(6.0), None));
    }

    #[test]
    fn nothing_known_is_none() {
        assert_eq!(gains(&[("TITLE", "-3 dB")]), None);
        assert_eq!(gains(&[("REPLAYGAIN_TRACK_GAIN", "loud")]), None);
    }
}
