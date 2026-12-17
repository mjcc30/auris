//! Format reported for a stream whose decoder gave no metadata.

/// Converts an output spec into [`auris_core::AudioFormat`] (for streams
/// without metadata, e.g. line-in capture #75).
pub(crate) fn spec_format(spec: crate::decoder::OutputSpec) -> auris_core::AudioFormat {
    if spec.is_dsd_dop {
        auris_core::AudioFormat::Dsd {
            sample_rate: spec.rate,
            channels: spec.channels,
        }
    } else {
        auris_core::AudioFormat::Pcm {
            sample_rate: spec.rate,
            bits: spec.bits,
            channels: spec.channels,
        }
    }
}
