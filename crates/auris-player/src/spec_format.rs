//! Format reported for a stream whose decoder gave no metadata.

/// Converts an output spec into [`auris_core::AudioFormat`] (for streams
/// without metadata, e.g. line-in capture #75).
pub(crate) fn spec_format(spec: crate::decoder::OutputSpec) -> auris_core::AudioFormat {
    if spec.is_dsd_dop {
        auris_core::AudioFormat::Dsd {
            // DoP carries 16 DSD bits per frame: the DSD rate is the carrier x 16.
            sample_rate: spec.rate * 16,
            channels: spec.channels,
        }
    } else {
        auris_core::AudioFormat::Pcm {
            sample_rate: spec.rate,
            bits: spec.bits,
            channels: spec.channels,
            codec: None,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::spec_format;
    use crate::decoder::OutputSpec;
    use auris_core::AudioFormat;

    #[test]
    fn dop_stream_reports_the_dsd_rate_not_the_carrier_754() {
        // DSD128 over DoP: 352.8 kHz carrier, 5.6448 MHz DSD rate (AudioFormat::Dsd convention).
        let spec = OutputSpec {
            rate: 352_800,
            channels: 2,
            bits: 24,
            is_dsd_dop: true,
        };
        assert_eq!(
            spec_format(spec),
            AudioFormat::Dsd {
                sample_rate: 5_644_800,
                channels: 2
            }
        );
    }
}
