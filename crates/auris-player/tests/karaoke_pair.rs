//! Unit tests for the mono-safe karaoke pair extraction (#351).

use auris_player::karaoke::{KaraokeCfg, karaoke_pair};

#[test]
fn mono_duplique_l_echantillon_sur_l_et_r() {
    // 1152 mono samples, exactly like a mono m3u8 radio chunk.
    let v: Vec<f32> = (0..1152).map(|i| i as f32 / 1152.0 - 0.5).collect();
    let cfg = KaraokeCfg::default(); // disabled
    for f in 0..1152 {
        let (l, r) = karaoke_pair(&v, f, 1, cfg);
        assert_eq!(l, v[f]);
        assert_eq!(r, v[f]);
    }
}

#[test]
fn mono_avec_karaoke_active_ne_panique_pas() {
    let v: Vec<f32> = (0..1152).map(|i| i as f32 / 1152.0 - 0.5).collect();
    let cfg = KaraokeCfg {
        enabled: true,
        intensity: 80,
    };
    // Last frame first: this is the one that read v[1152] before the fix.
    let (l, r) = karaoke_pair(&v, 1151, 1, cfg);
    assert_eq!(l, v[1151]);
    assert_eq!(r, v[1151]);
    for f in 0..1152 {
        let (l, r) = karaoke_pair(&v, f, 1, cfg);
        assert_eq!(l, v[f]);
        assert_eq!(r, v[f]);
    }
}

#[test]
fn stereo_sans_karaoke_est_l_identite() {
    let v = vec![0.5, -0.5, 0.25, -0.25];
    let cfg = KaraokeCfg::default();
    assert_eq!(karaoke_pair(&v, 0, 2, cfg), (0.5, -0.5));
    assert_eq!(karaoke_pair(&v, 1, 2, cfg), (0.25, -0.25));
}

#[test]
fn stereo_avec_karaoke_reduit_le_mid() {
    let v = vec![0.8, 0.8, 0.6, -0.6];
    let cfg = KaraokeCfg {
        enabled: true,
        intensity: 100,
    };
    // intensity 100 -> k = 0 -> (side, -side): mid fully removed.
    let (l, r) = karaoke_pair(&v, 0, 2, cfg);
    assert!((l - 0.0).abs() < 1e-6 && (r - 0.0).abs() < 1e-6);
    let (l, r) = karaoke_pair(&v, 1, 2, cfg);
    assert!((l - 0.6).abs() < 1e-6 && (r - (-0.6)).abs() < 1e-6);
}
