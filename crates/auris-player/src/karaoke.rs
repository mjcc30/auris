//! Mode karaoké « Sing » (#119) : réduction de la voix lead par DSP local.
//!
//! Principe mid/side : la voix lead est quasi centrée (présente à l'identique
//! sur L et R), donc dans le signal *mid* = (L+R)/2, tandis que les
//! instruments panoramiques vivent dans le *side* = (L−R)/2. Atténuer le
//! mid avec un facteur k retire la voix sans toucher au side.
//!
//! - OFF / intensité 0 : bypass bit-exact (aucun calcul, identité stricte).
//! - Traitement par trame, sans resampling ni tampon : latence ajoutée nulle.
//! - Chemin DoP/DSD non touché (bit-perfect conservé).

/// Config du karaoké poussée à chaud depuis les réglages playback.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct KaraokeCfg {
    pub enabled: bool,
    /// 0–100 % d'atténuation du mid.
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

/// Atténue le canal central (voix) d'une trame stéréo. Identité stricte si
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
        // signal purement centré (voix seule) : mid = x, side = 0 -> tout part
        let (l, r) = reduce_vocals(0.8, 0.8, 100);
        assert!(l.abs() < 1e-7 && r.abs() < 1e-7);
        // intensité 50 % : le mid est divisé par 2
        let (l, r) = reduce_vocals(0.8, 0.8, 50);
        assert!((l - 0.4).abs() < 1e-6 && (r - 0.4).abs() < 1e-6);
    }

    #[test]
    fn side_conserve() {
        // signal purement latéral (instrument panoramique) : mid = 0 -> inchangé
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
