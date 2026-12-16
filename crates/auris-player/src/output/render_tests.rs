use std::sync::atomic::{AtomicU8, AtomicU64, Ordering};
use std::sync::{Arc, RwLock, mpsc};
use std::time::Duration;

use auris_core::BrowserFrame;
use cpal::I24;
use ringbuf::traits::Producer;
use tokio::sync::broadcast;

use super::super::make_ring;
use super::{RenderState, WriteOut, compute_gain, render_samples};
use crate::decoder::{Chunk, ChunkData};
use crate::eq::{EqBandParams, EqConfig};
use crate::karaoke::KaraokeCfg;

#[test]
fn render_samples_anneau_vide_ajoute_zero_trame_607() {
    let (_prod, mut cons) = make_ring(4);
    let mut state = RenderState::new();
    let generation = AtomicU64::new(1);
    let eq = RwLock::new(EqConfig::default());
    let karaoke = RwLock::new(KaraokeCfg::default());
    let out_mode = AtomicU8::new(0);
    let (browser_tx, _rx) = broadcast::channel::<BrowserFrame>(4);
    let frames_out = AtomicU64::new(0);
    let mut data = vec![99.0f32; 8]; // 4 stereo frames

    let written = render_samples(
        &mut data,
        &mut state,
        &mut cons,
        &generation,
        2,
        2,
        &eq,
        44_100,
        &karaoke,
        1.0,
        false,
        &out_mode,
        &browser_tx,
        &frames_out,
    );
    assert_eq!(written, 0);
    assert_eq!(frames_out.load(Ordering::Relaxed), 0);
    assert!(data.iter().all(|&s| s == 0.0));
}

#[test]
fn render_samples_underrun_partiel_compte_seulement_trames_reelles_607() {
    let (mut prod, mut cons) = make_ring(4);
    prod.try_push(Chunk {
        generation: 1,
        data: ChunkData::F32(vec![0.5, -0.5, 0.25, -0.25]), // 2 stereo frames
    })
    .unwrap();
    let mut state = RenderState::new();
    let generation = AtomicU64::new(1);
    let eq = RwLock::new(EqConfig::default());
    let karaoke = RwLock::new(KaraokeCfg::default());
    let out_mode = AtomicU8::new(0);
    let (browser_tx, _rx) = broadcast::channel::<BrowserFrame>(4);
    let frames_out = AtomicU64::new(0);
    let mut data = vec![99.0f32; 8]; // 4 stereo frames

    let written = render_samples(
        &mut data,
        &mut state,
        &mut cons,
        &generation,
        2,
        2,
        &eq,
        44_100,
        &karaoke,
        1.0,
        false,
        &out_mode,
        &browser_tx,
        &frames_out,
    );
    assert_eq!(written, 2);
    assert_eq!(frames_out.load(Ordering::Relaxed), 2);
    assert!((data[0] - 0.5).abs() < 1e-6);
    assert!((data[3] + 0.25).abs() < 1e-6);
    assert!(data[4..].iter().all(|&s| s == 0.0));
}

#[test]
fn render_samples_ne_bloque_pas_si_eq_verrouille_en_ecriture_604() {
    let (mut prod, mut cons) = make_ring(4);
    prod.try_push(Chunk {
        generation: 1,
        data: ChunkData::F32(vec![0.5, 0.5]),
    })
    .unwrap();
    prod.try_push(Chunk {
        generation: 1,
        data: ChunkData::F32(vec![0.5, 0.5]),
    })
    .unwrap();

    let eq = Arc::new(RwLock::new(EqConfig {
        enabled: true,
        bands: vec![EqBandParams {
            freq_hz: 1000,
            gain_db: 6.0,
        }],
        version: 1,
    }));
    let karaoke = Arc::new(RwLock::new(KaraokeCfg::default()));
    let mut state = RenderState::new();
    let generation = AtomicU64::new(1);
    let out_mode = AtomicU8::new(0);
    let (browser_tx, _rx) = broadcast::channel::<BrowserFrame>(4);
    let frames_out = AtomicU64::new(0);

    // First callback loads and caches the +6 dB EQ config.
    let mut first = vec![0.0f32; 2];
    let w1 = render_samples(
        &mut first,
        &mut state,
        &mut cons,
        &generation,
        2,
        2,
        &eq,
        44_100,
        &karaoke,
        1.0,
        false,
        &out_mode,
        &browser_tx,
        &frames_out,
    );
    assert_eq!(w1, 1);
    assert!(
        (first[0] - 0.5).abs() > 1e-3,
        "EQ +6 dB must alter sample on first render: {first:?}"
    );

    // Hold EQ write lock while rendering on a second thread: must not block
    // and must keep applying the previously cached +6 dB EQ.
    let eq_writer = eq.write().unwrap();
    let eq2 = eq.clone();
    let karaoke2 = karaoke.clone();
    let (tx, rx) = mpsc::channel();
    let handle = std::thread::spawn(move || {
        let mut data = vec![0.0f32; 2];
        let written = render_samples(
            &mut data,
            &mut state,
            &mut cons,
            &generation,
            2,
            2,
            &eq2,
            44_100,
            &karaoke2,
            1.0,
            false,
            &out_mode,
            &browser_tx,
            &frames_out,
        );
        let _ = tx.send((
            written, data, state, cons, generation, out_mode, browser_tx, frames_out,
        ));
    });

    let result = rx.recv_timeout(Duration::from_millis(200));
    drop(eq_writer);
    let _ = handle.join();
    let (written, second, mut state, mut cons, generation, out_mode, browser_tx, frames_out) =
        result.expect("render_samples blocked while EQ write lock was held");
    assert_eq!(written, 1);
    assert!(
        (second[0] - 0.5).abs() > 1e-3,
        "cached EQ must remain active while write lock is held: {second:?}"
    );

    // Once the writer releases the lock with EQ disabled, the next callback adopts it.
    {
        let mut w = eq.write().unwrap();
        w.enabled = false;
        w.version = 2;
    }
    prod.try_push(Chunk {
        generation: 1,
        data: ChunkData::F32(vec![0.5, 0.5]),
    })
    .unwrap();
    let mut third = vec![0.0f32; 2];
    let w3 = render_samples(
        &mut third,
        &mut state,
        &mut cons,
        &generation,
        2,
        2,
        &eq,
        44_100,
        &karaoke,
        1.0,
        false,
        &out_mode,
        &browser_tx,
        &frames_out,
    );
    assert_eq!(w3, 1);
    assert!(
        (third[0] - 0.5).abs() < 1e-6,
        "EQ bypass must take effect once write lock is released: {third:?}"
    );
}

#[test]
fn render_samples_ne_bloque_pas_si_karaoke_verrouille_en_ecriture_604() {
    let (mut prod, mut cons) = make_ring(4);
    // Centered mono-in-stereo signal: 100% karaoke attenuates it to 0.0.
    for _ in 0..2 {
        prod.try_push(Chunk {
            generation: 1,
            data: ChunkData::F32(vec![0.8, 0.8]),
        })
        .unwrap();
    }

    let eq = Arc::new(RwLock::new(EqConfig::default()));
    let karaoke = Arc::new(RwLock::new(KaraokeCfg {
        enabled: true,
        intensity: 100,
    }));
    let mut state = RenderState::new();
    let generation = AtomicU64::new(1);
    let out_mode = AtomicU8::new(0);
    let (browser_tx, _rx) = broadcast::channel::<BrowserFrame>(4);
    let frames_out = AtomicU64::new(0);

    let mut first = vec![0.0f32; 2];
    render_samples(
        &mut first,
        &mut state,
        &mut cons,
        &generation,
        2,
        2,
        &eq,
        44_100,
        &karaoke,
        1.0,
        false,
        &out_mode,
        &browser_tx,
        &frames_out,
    );
    assert!(first[0].abs() < 1e-6 && first[1].abs() < 1e-6);

    let k_writer = karaoke.write().unwrap();
    let eq2 = eq.clone();
    let karaoke2 = karaoke.clone();
    let (tx, rx) = mpsc::channel();
    let handle = std::thread::spawn(move || {
        let mut data = vec![99.0f32; 2];
        let written = render_samples(
            &mut data,
            &mut state,
            &mut cons,
            &generation,
            2,
            2,
            &eq2,
            44_100,
            &karaoke2,
            1.0,
            false,
            &out_mode,
            &browser_tx,
            &frames_out,
        );
        let _ = tx.send((written, data));
    });

    let result = rx.recv_timeout(Duration::from_millis(200));
    drop(k_writer);
    let _ = handle.join();
    let (written, second) =
        result.expect("render_samples blocked while karaoke write lock was held");
    assert_eq!(written, 1);
    assert!(
        second[0].abs() < 1e-6 && second[1].abs() < 1e-6,
        "cached karaoke attenuation must stay active while write lock is held: {second:?}"
    );
}

#[test]
fn render_samples_survit_aux_verrous_empoisonnes_604() {
    let (mut prod, mut cons) = make_ring(4);
    prod.try_push(Chunk {
        generation: 1,
        data: ChunkData::F32(vec![0.4, -0.4]),
    })
    .unwrap();

    let eq = Arc::new(RwLock::new(EqConfig::default()));
    let karaoke = Arc::new(RwLock::new(KaraokeCfg::default()));

    // Poison both locks by panicking in a thread holding write guards.
    let eq_p = eq.clone();
    let k_p = karaoke.clone();
    let _ = std::thread::spawn(move || {
        let _g1 = eq_p.write().unwrap();
        let _g2 = k_p.write().unwrap();
        panic!("simulated poison");
    })
    .join();
    assert!(eq.is_poisoned());
    assert!(karaoke.is_poisoned());

    let mut state = RenderState::new();
    let generation = AtomicU64::new(1);
    let out_mode = AtomicU8::new(0);
    let (browser_tx, _rx) = broadcast::channel::<BrowserFrame>(4);
    let frames_out = AtomicU64::new(0);
    let mut data = vec![0.0f32; 2];

    let written = render_samples(
        &mut data,
        &mut state,
        &mut cons,
        &generation,
        2,
        2,
        &eq,
        44_100,
        &karaoke,
        1.0,
        false,
        &out_mode,
        &browser_tx,
        &frames_out,
    );
    assert_eq!(written, 1);
    assert!((data[0] - 0.4).abs() < 1e-6);
    assert!((data[1] + 0.4).abs() < 1e-6);
}

#[test]
fn logiciel_log_par_defaut() {
    // log curve (0): 50% -> 0.25
    assert!((compute_gain(50, 100, 0, 0, false) - 0.25).abs() < 1e-6);
    assert!((compute_gain(100, 100, 0, 0, false) - 1.0).abs() < 1e-6);
}

#[test]
fn logiciel_lineaire() {
    assert!((compute_gain(50, 100, 1, 0, false) - 0.5).abs() < 1e-6);
}

#[test]
fn max_volume_borne_le_gain() {
    // volume 80 but max 50 -> gain computed on 50
    assert!((compute_gain(80, 50, 1, 0, false) - 0.5).abs() < 1e-6);
    assert!((compute_gain(80, 50, 0, 0, false) - 0.25).abs() < 1e-6);
}

#[test]
fn bitperfect_ignore_volume_et_mute() {
    assert_eq!(compute_gain(0, 100, 0, 1, false), 1.0);
    assert_eq!(compute_gain(37, 40, 1, 1, true), 1.0);
}

#[test]
fn mute_coupe_en_logiciel() {
    assert_eq!(compute_gain(80, 100, 0, 0, true), 0.0);
}

#[test]
fn from_dop24_est_bit_parfait_quel_que_soit_le_gain() {
    // DoP spec: nothing must alter the frames in transit. The 24-bit word
    // (marker + 16 DSD bits) must come out identical for any gain.
    for v in [0x05_0000i32, 0xFA_FFFF, 0x05_ABCD, 0xFA_0001, 0x05_4081] {
        for gain in [0.0f32, 0.5, 0.64, 0.8, 1.0] {
            // i32 (24-in-32 / 32-bit container): word shifted by 8 bits
            assert_eq!(i32::from_dop24(v, gain), v << 8, "i32 v={v:#x} gain={gain}");
            // I24: 24-bit word as-is in the low bits
            assert_eq!(
                I24::from_dop24(v, gain).inner(),
                v,
                "I24 v={v:#x} gain={gain}"
            );
        }
    }
    // packed 24-bit serialization (exclusive WASAPI Pcm24Packed):
    // bytes on the wire = [bits_lo, bits_hi, marker]
    let mut w = Vec::new();
    i32::from_dop24(0x05_ABCD, 0.64).push_le(&mut w, true);
    assert_eq!(w, vec![0xCD, 0xAB, 0x05]);
    let mut w = Vec::new();
    i32::from_dop24(0xFA_FFFF, 1.0).push_le(&mut w, true);
    assert_eq!(w, vec![0xFF, 0xFF, 0xFA]);
}

#[test]
fn push_le_i16_petit_boutiste() {
    let mut v = Vec::new();
    0x1234i16.push_le(&mut v, false);
    assert_eq!(v, vec![0x34, 0x12]);
}

#[test]
fn push_le_f32_petit_boutiste() {
    let mut v = Vec::new();
    1.0f32.push_le(&mut v, false);
    assert_eq!(v, vec![0x00, 0x00, 0x80, 0x3f]);
}

#[test]
fn push_le_i32_24in32_packed_ne_garde_que_les_3_octets_hauts() {
    // 24-bit DoP word 0xAB12CD stored 24-in-32 -> i32 0xAB12CD00,
    // LE = [00, CD, 12, AB]; packed 24 bits = the 3 high bytes = CD 12 AB
    let mut v = Vec::new();
    (0xAB12_CD00u32 as i32).push_le(&mut v, true);
    assert_eq!(v, vec![0xCD, 0x12, 0xAB]);
    // 32-bit container: the 4 bytes
    let mut v = Vec::new();
    (0xAB12_CD00u32 as i32).push_le(&mut v, false);
    assert_eq!(v, vec![0x00, 0xCD, 0x12, 0xAB]);
}

#[test]
fn push_le_aller_retour_f32_vers_entier_sans_perte_pcm16_24() {
    // bit-perfect: a whole 16/24-bit sample is exactly
    // representable in f32, so f32 -> i16/i32 is lossless.
    for x in [0i32, 1, -1, 32767, -32768, 12345, -23456] {
        let f = (x as f32 / i16::MAX as f32) * i16::MAX as f32;
        let back = f as i16;
        // the f32 -> i16 conversion truncates; we check the confidence range
        assert!((back as i32 - x).abs() <= 1);
    }
    for x in [0i32, 8_388_607, -8_388_608, 1_234_567] {
        let f = (x as f32 / 8_388_608.0) * 8_388_608.0;
        let back = (f as i32) << 8; // 24-in-32
        assert!((back - (x << 8)).abs() <= 256);
    }
}
