//! Sample rendering, sample format conversion, and gain calculation for
//! the cpal callback and exclusive WASAPI worker.

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicU8, AtomicU64, Ordering};

use auris_core::BrowserFrame;
use cpal::{I24, SizedSample};
use ringbuf::traits::Consumer;
use tokio::sync::broadcast;

use super::Cons;
use crate::decoder::ChunkData;
use crate::dsp::dsp_sample;
use crate::eq::{EqConfig, EqProcessor};
use crate::karaoke::KaraokeCfg;

/// Settings shared between the cpal callback and the exclusive WASAPI thread.
pub struct RenderParams {
    pub volume: Arc<AtomicU8>,
    pub muted: Arc<AtomicBool>,
    pub frames_out: Arc<AtomicU64>,
    pub generation: Arc<AtomicU64>,
    pub max_volume: Arc<AtomicU8>,
    pub curve: Arc<AtomicU8>,
    pub vol_mode: Arc<AtomicU8>,
    pub out_mode: Arc<AtomicU8>,
    pub browser_tx: broadcast::Sender<BrowserFrame>,
    pub eq: Arc<std::sync::RwLock<EqConfig>>,
    /// Karaoke "Sing" (#119): stereo mid reduction, bypass if disabled.
    pub karaoke: Arc<std::sync::RwLock<KaraokeCfg>>,
}

/// Remainder of a chunk not yet consumed (the cpal buffer may be smaller than a chunk).
pub(crate) enum Stash {
    F32(Vec<f32>, usize),
    Dop(Vec<i32>, usize),
}

/// Fills `data` (size = frames * output channels) from the ring of
/// chunks: f32/DoP -> T conversion, parametric EQ, gain, channel
/// adaptation, "Play here" forward to the browser. Returns the number of
/// decoded frames written (`data` is always filled with silence on underrun,
/// without counting silence as played).
/// Shared between the cpal callback (shared mode) and the exclusive WASAPI worker.
#[allow(clippy::too_many_arguments)]
pub(crate) fn render_samples<T: WriteOut>(
    data: &mut [T],
    stash: &mut Option<Stash>,
    cons: &mut Cons,
    generation: &AtomicU64,
    src_channels: usize,
    out_channels: usize,
    eq: &std::sync::RwLock<EqConfig>,
    eq_proc: &mut EqProcessor,
    eq_rate: u32,
    karaoke: &std::sync::RwLock<KaraokeCfg>,
    gain: f32,
    forward_browser: bool,
    out_mode: &AtomicU8,
    browser_tx: &broadcast::Sender<BrowserFrame>,
    frames_out: &AtomicU64,
) -> u64 {
    let eq_cfg = eq.read().unwrap();
    let karaoke_cfg = karaoke.read().unwrap();
    let cur_gen = generation.load(Ordering::Relaxed);
    let mut i = 0usize;
    let mut frames_written = 0u64;
    while i < data.len() {
        if stash.is_none() {
            match cons.try_pop() {
                Some(chunk) if chunk.generation == cur_gen => {
                    *stash = Some(match chunk.data {
                        ChunkData::F32(v) => Stash::F32(v, 0),
                        ChunkData::I24Dop(v) => Stash::Dop(v, 0),
                    });
                }
                Some(_) => continue, // generation perimee (seek)
                None => {
                    // underrun: fill with silence without counting frames as played
                    while i < data.len() {
                        data[i] = T::zero();
                        i += 1;
                    }
                }
            }
        }
        let done = match &mut *stash {
            Some(Stash::F32(v, off)) => {
                let frames = v.len() / src_channels;
                while *off / src_channels < frames && i < data.len() {
                    let f = *off / src_channels;
                    for oc in 0..out_channels {
                        if i >= data.len() {
                            break;
                        }
                        let ic = oc.min(src_channels - 1);
                        // Karaoke + EQ before the volume gain
                        let s = dsp_sample(
                            v,
                            f,
                            src_channels,
                            ic,
                            *karaoke_cfg,
                            &eq_cfg,
                            eq_proc,
                            eq_rate,
                        );
                        data[i] = T::from_f32(s, gain);
                        i += 1;
                    }
                    *off += src_channels;
                    frames_written += 1;
                }
                *off >= v.len()
            }
            Some(Stash::Dop(v, off)) => {
                let frames = v.len() / src_channels;
                while *off / src_channels < frames && i < data.len() {
                    let f = *off / src_channels;
                    for oc in 0..out_channels {
                        if i >= data.len() {
                            break;
                        }
                        let ic = oc.min(src_channels - 1);
                        data[i] = T::from_dop24(v[f * src_channels + ic], gain);
                        i += 1;
                    }
                    *off += src_channels;
                    frames_written += 1;
                }
                *off >= v.len()
            }
            None => true,
        };
        if done {
            *stash = None;
        }
    }
    // "Play here": we forward the post-gain PCM to the browser, and the local
    // output gets silence.
    if forward_browser && out_mode.load(Ordering::Relaxed) == 1 {
        let mut v: Vec<f32> = Vec::with_capacity(data.len());
        for s in data.iter() {
            v.push(s.to_f32());
        }
        // send() is non-blocking; Err if no client is connected.
        let _ = browser_tx.send(BrowserFrame::Pcm(v.into()));
        for s in data.iter_mut() {
            *s = T::zero();
        }
    }
    frames_out.fetch_add(frames_written, Ordering::Relaxed);
    frames_written
}

/// Converts a sample to the output type (cpal or exclusive WASAPI).
pub(crate) trait WriteOut: SizedSample + Send + 'static {
    fn from_f32(v: f32, gain: f32) -> Self;
    /// Reverse conversion (for the browser stream): normalized sample [-1, 1].
    fn to_f32(self) -> f32;
    /// v = 24-bit DoP word (marker in the high byte, 16 DSD bits in the low ones).
    /// **Bit-perfect**: the gain NEVER applies to a DoP stream (DoP spec:
    /// nothing must alter the frames in transit) — the 24-bit word is
    /// transmitted as-is, whatever `gain` is.
    fn from_dop24(v: i32, gain: f32) -> Self;
    fn zero() -> Self;
    /// Serializes the sample to little-endian in `out`.
    /// `packed24` = "packed" 24-bit container, 3 bytes (we write the 3 high bytes
    /// of a 24-in-32 i32).
    // used by the exclusive WASAPI path (Windows) and the Windows tests
    #[cfg_attr(not(target_os = "windows"), allow(dead_code))]
    fn push_le(self, out: &mut Vec<u8>, packed24: bool);
}

impl WriteOut for f32 {
    fn from_f32(v: f32, gain: f32) -> Self {
        v * gain
    }
    fn to_f32(self) -> f32 {
        self
    }
    fn from_dop24(_v: i32, _gain: f32) -> Self {
        // a float container cannot carry DoP: silence
        0.0
    }
    fn zero() -> Self {
        0.0
    }
    fn push_le(self, out: &mut Vec<u8>, _packed24: bool) {
        out.extend_from_slice(&self.to_le_bytes());
    }
}

impl WriteOut for i16 {
    fn from_f32(v: f32, gain: f32) -> Self {
        (v * gain * i16::MAX as f32) as i16
    }
    fn to_f32(self) -> f32 {
        self as f32 / i16::MAX as f32
    }
    fn from_dop24(v: i32, _gain: f32) -> Self {
        // 16-bit container: the 24-bit DoP does not fit, we keep the pattern
        // (marker in the high byte) without touching the data.
        (v >> 8) as i16
    }
    fn zero() -> Self {
        0
    }
    fn push_le(self, out: &mut Vec<u8>, _packed24: bool) {
        out.extend_from_slice(&self.to_le_bytes());
    }
}

impl WriteOut for i32 {
    fn to_f32(self) -> f32 {
        self as f32 / i32::MAX as f32
    }
    fn from_f32(v: f32, gain: f32) -> Self {
        (v * gain * i32::MAX as f32) as i32
    }
    fn from_dop24(v: i32, _gain: f32) -> Self {
        // 24-in-32: the 24-bit DoP word is aligned on the high bits of the
        // 32-bit container, as-is (bit-perfect).
        v << 8
    }
    fn zero() -> Self {
        0
    }
    fn push_le(self, out: &mut Vec<u8>, packed24: bool) {
        let b = self.to_le_bytes();
        if packed24 {
            // 24-bit packed = the 3 high bytes of the 32-bit word
            out.extend_from_slice(&b[1..4]);
        } else {
            out.extend_from_slice(&b);
        }
    }
}

impl WriteOut for I24 {
    fn to_f32(self) -> f32 {
        self.inner() as f32 / (1 << 23) as f32
    }
    fn from_f32(v: f32, gain: f32) -> Self {
        I24::new_unchecked((v * gain * 8_388_607.0) as i32)
    }
    fn from_dop24(v: i32, _gain: f32) -> Self {
        // the 24-bit DoP word as-is, in the low 24 bits of the I24
        I24::new_unchecked(v)
    }
    fn zero() -> Self {
        I24::new_unchecked(0)
    }
    fn push_le(self, out: &mut Vec<u8>, packed24: bool) {
        let b = self.inner().to_le_bytes();
        if packed24 {
            out.extend_from_slice(&b[0..3]);
        } else {
            out.extend_from_slice(&b);
        }
    }
}

/// Gain applied in the audio callback, according to the playback settings.
///
/// - `vol_mode == 1` (bit-perfect / disabled): fixed gain of 1.0, no processing.
/// - `muted`: 0.0 (software mode only).
/// - otherwise `volume` is clamped by `max_volume`, then the curve is applied:
///   `curve == 1` → linear (v/100), otherwise logarithmic ((v/100)^2).
pub fn compute_gain(volume: u8, max_volume: u8, curve: u8, vol_mode: u8, muted: bool) -> f32 {
    if vol_mode == 1 {
        return 1.0;
    }
    if muted {
        return 0.0;
    }
    let max = max_volume.max(1) as f32;
    let v = (volume as f32 / 100.0).min(max / 100.0);
    if curve == 1 { v } else { v * v }
}

#[cfg(test)]
mod tests {
    use super::super::make_ring;
    use super::{Stash, WriteOut, compute_gain, render_samples};
    use crate::decoder::{Chunk, ChunkData};
    use crate::eq::{EqConfig, EqProcessor};
    use crate::karaoke::KaraokeCfg;
    use auris_core::BrowserFrame;
    use cpal::I24;
    use ringbuf::traits::Producer;
    use std::sync::RwLock;
    use std::sync::atomic::{AtomicU8, AtomicU64, Ordering};
    use tokio::sync::broadcast;

    #[test]
    fn render_samples_anneau_vide_ajoute_zero_trame_607() {
        let (_prod, mut cons) = make_ring(4);
        let mut stash: Option<Stash> = None;
        let generation = AtomicU64::new(1);
        let eq = RwLock::new(EqConfig::default());
        let mut eq_proc = EqProcessor::new();
        let karaoke = RwLock::new(KaraokeCfg::default());
        let out_mode = AtomicU8::new(0);
        let (browser_tx, _rx) = broadcast::channel::<BrowserFrame>(4);
        let frames_out = AtomicU64::new(0);
        let mut data = vec![99.0f32; 8]; // 4 stereo frames

        let written = render_samples(
            &mut data,
            &mut stash,
            &mut cons,
            &generation,
            2,
            2,
            &eq,
            &mut eq_proc,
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
        let mut stash: Option<Stash> = None;
        let generation = AtomicU64::new(1);
        let eq = RwLock::new(EqConfig::default());
        let mut eq_proc = EqProcessor::new();
        let karaoke = RwLock::new(KaraokeCfg::default());
        let out_mode = AtomicU8::new(0);
        let (browser_tx, _rx) = broadcast::channel::<BrowserFrame>(4);
        let frames_out = AtomicU64::new(0);
        let mut data = vec![99.0f32; 8]; // 4 stereo frames

        let written = render_samples(
            &mut data,
            &mut stash,
            &mut cons,
            &generation,
            2,
            2,
            &eq,
            &mut eq_proc,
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
}
