//! Karaoke "Sing" mode (#119): lead vocal reduction by local DSP.
//!
//! Mid/side principle: the lead vocal is quasi-centered (present identically
//! on L and R), hence in the *mid* signal = (L+R)/2, while the
//! panned instruments live in the *side* = (L−R)/2. Attenuating the
//! mid with a factor k removes the vocal without touching the side.
//!
//! - OFF / intensity 0: bit-exact bypass (no computation, strict identity).
//! - Frame-by-frame processing, no resampling nor buffering: zero added latency.
//! - DoP/DSD path untouched (bit-perfect preserved).

/// Karaoke config pushed hot from the playback settings.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct KaraokeCfg {
    pub enabled: bool,
    /// 0–100 % mid attenuation.
    pub intensity: u8,
}

impl Default for KaraokeCfg {
    fn default() -> Self {
        KaraokeCfg {
            enabled: false,
            intensity: 70,
        }
    }
}

/// Attenuates the center channel (vocal) of a stereo frame. Strict identity if
/// `intensity == 0`.
#[inline]
pub fn reduce_vocals(l: f32, r: f32, intensity: u8) -> (f32, f32) {
    if intensity == 0 {
        return (l, r);
    }
    let k = 1.0 - (intensity.min(100) as f32 / 100.0);
    let mid = (l + r) * 0.5;
    let side = (l - r) * 0.5;
    (mid * k + side, mid * k - side)
}

/// (L, R) pair of frame `frame` for karaoke, **mono-safe**: in mono
/// (`src_channels == 1`) the sample is duplicated on L and R and
/// `v[base + 1]` is never read (otherwise out of bounds, #351).
#[inline]
pub fn karaoke_pair(v: &[f32], frame: usize, src_channels: usize, cfg: KaraokeCfg) -> (f32, f32) {
    let base = frame * src_channels;
    if src_channels >= 2 {
        let (l, r) = (v[base], v[base + 1]);
        if cfg.enabled {
            reduce_vocals(l, r, cfg.intensity)
        } else {
            (l, r)
        }
    } else {
        let m = v[base];
        (m, m)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn intensite_zero_est_identite_stricte() {
        for (l, r) in [(0.5f32, -0.25f32), (1.0, 1.0), (-0.8, 0.3), (0.0, 0.0)] {
            let (ol, orr) = reduce_vocals(l, r, 0);
            assert_eq!(ol, l);
            assert_eq!(orr, r);
        }
    }

    #[test]
    fn voix_centree_attenuee_a_100() {
        // purely centered signal (vocal only): mid = x, side = 0 -> everything goes
        let (l, r) = reduce_vocals(0.8, 0.8, 100);
        assert!(l.abs() < 1e-7 && r.abs() < 1e-7);
        // intensity 50 %: the mid is halved
        let (l, r) = reduce_vocals(0.8, 0.8, 50);
        assert!((l - 0.4).abs() < 1e-6 && (r - 0.4).abs() < 1e-6);
    }

    #[test]
    fn side_conserve() {
        // purely lateral signal (panned instrument): mid = 0 -> unchanged
        let (l, r) = reduce_vocals(0.6, -0.6, 100);
        assert!((l - 0.6).abs() < 1e-6 && (r + 0.6).abs() < 1e-6);
    }

    #[test]
    fn intensite_bornee_a_100() {
        let (l, r) = reduce_vocals(0.5, 0.5, 250);
        assert!(l.abs() < 1e-7 && r.abs() < 1e-7);
    }

    #[test]
    fn cfg_defaut_desactive() {
        let c = KaraokeCfg::default();
        assert!(!c.enabled);
        assert_eq!(c.intensity, 70);
    }
}
