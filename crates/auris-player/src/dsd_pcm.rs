//! DSD -> PCM conversion (#753), for the outputs that cannot carry DoP
//! (browser, Cast) and for `dsd_mode = pcm`.
//!
//! Input: the DoP frames of the DSD decoder (16 DSD bits per frame and
//! channel, oldest bit in bit 15). Output: f32 PCM at 88.2 kHz for the
//! 44.1 kHz family (96 kHz for the 48 kHz one), whatever the DSD rate
//! (DSD64 to DSD512).
//! - stage 1: FIR on the 1-bit stream decimating by 8, one byte lookup
//!   table per group of 8 taps (the classic dsd2pcm method);
//! - then FIR stages decimating by 2, the last one low-passing at 28 kHz to
//!   drop the ultrasonic noise DSD carries above the audio band.
//!
//! Runs in the decode worker, never in the audio callback.

use auris_core::Result;

use crate::decoder::{ChunkData, Decoder, OutputSpec, TrackMeta};

/// Lowest PCM rate the halving stages stop at (44.1 kHz family).
const MIN_OUT_RATE: u32 = 88_200;
const STAGE1_TAPS: usize = 96;
const HALF_TAPS: usize = 47;
const FINAL_TAPS: usize = 63;
/// Cut-off of the last stage: keeps the audio band, drops DSD noise.
const FINAL_CUTOFF_HZ: f64 = 28_000.0;

/// Windowed-sinc (Blackman) low-pass, unity DC gain. `fc` relative to the
/// input rate (0.5 = Nyquist).
fn lowpass(taps: usize, fc: f64) -> Vec<f64> {
    let m = (taps - 1) as f64;
    let mut h: Vec<f64> = (0..taps)
        .map(|i| {
            let x = i as f64 - m / 2.0;
            let sinc = if x == 0.0 {
                2.0 * fc
            } else {
                (2.0 * std::f64::consts::PI * fc * x).sin() / (std::f64::consts::PI * x)
            };
            let w = 0.42 - 0.5 * (2.0 * std::f64::consts::PI * i as f64 / m).cos()
                + 0.08 * (4.0 * std::f64::consts::PI * i as f64 / m).cos();
            sinc * w
        })
        .collect();
    let sum: f64 = h.iter().sum();
    h.iter_mut().for_each(|v| *v /= sum);
    h
}

/// PCM rate reached from `dsd_rate` (Hz): `dsd_rate / 8`, halved while it
/// stays at or above [`MIN_OUT_RATE`]. Returns (rate, halving stages).
pub(crate) fn out_rate(dsd_rate: u32) -> (u32, usize) {
    let mut rate = dsd_rate / 8;
    let mut stages = 0;
    while rate / 2 >= MIN_OUT_RATE {
        rate /= 2;
        stages += 1;
    }
    (rate, stages)
}

/// Stage 1: 1-bit FIR decimating by 8, fed one DSD byte (oldest bit in
/// bit 7) per output sample.
struct BitStage {
    /// tables[g][byte]: contribution of the byte that is `g` bytes old.
    tables: Vec<[f32; 256]>,
    /// Last bytes, newest first.
    hist: Vec<u8>,
}

impl BitStage {
    fn new(fc: f64) -> Self {
        let h = lowpass(STAGE1_TAPS, fc);
        let groups = STAGE1_TAPS / 8;
        let tables = (0..groups)
            .map(|g| {
                let mut t = [0f32; 256];
                for (b, slot) in t.iter_mut().enumerate() {
                    // bit j of the byte is (7 - j) bits older than its newest bit.
                    *slot = (0..8)
                        .map(|j| {
                            let s = if b >> j & 1 == 1 { 1.0 } else { -1.0 };
                            h[8 * g + j] * s
                        })
                        .sum::<f64>() as f32;
                }
                t
            })
            .collect();
        BitStage {
            tables,
            hist: vec![0x69; groups], // DSD idle pattern: silence
        }
    }

    fn push(&mut self, byte: u8) -> f32 {
        self.hist.rotate_right(1);
        self.hist[0] = byte;
        self.tables
            .iter()
            .zip(&self.hist)
            .map(|(t, &b)| t[b as usize])
            .sum()
    }
}

/// FIR decimating by 2.
struct HalfStage {
    taps: Vec<f32>,
    /// Ring of the last inputs, stored twice to read a contiguous window.
    hist: Vec<f32>,
    pos: usize,
    odd: bool,
}

impl HalfStage {
    fn new(taps: usize, fc: f64) -> Self {
        HalfStage {
            taps: lowpass(taps, fc).into_iter().map(|v| v as f32).collect(),
            hist: vec![0.0; 2 * taps],
            pos: 0,
            odd: false,
        }
    }

    fn push(&mut self, x: f32) -> Option<f32> {
        let n = self.taps.len();
        self.pos = if self.pos == 0 { n - 1 } else { self.pos - 1 };
        self.hist[self.pos] = x;
        self.hist[self.pos + n] = x;
        self.odd = !self.odd;
        if self.odd {
            return None;
        }
        let w = &self.hist[self.pos..self.pos + n];
        Some(w.iter().zip(&self.taps).map(|(a, b)| a * b).sum())
    }
}

/// The chain of one channel.
struct Chain {
    bits: BitStage,
    halves: Vec<HalfStage>,
}

impl Chain {
    fn new(dsd_rate: u32) -> Self {
        let (out, stages) = out_rate(dsd_rate);
        // Stage 1 passes the band the next stages keep, and stops before
        // the first image around dsd_rate / 8.
        let bits = BitStage::new(if stages == 0 {
            FINAL_CUTOFF_HZ / f64::from(dsd_rate)
        } else {
            0.06
        });
        let halves = (0..stages)
            .map(|i| {
                if i + 1 == stages {
                    HalfStage::new(FINAL_TAPS, FINAL_CUTOFF_HZ / f64::from(out * 2))
                } else {
                    HalfStage::new(HALF_TAPS, 0.25)
                }
            })
            .collect();
        Chain { bits, halves }
    }

    /// One DSD byte in, at most one PCM sample out.
    fn push(&mut self, byte: u8) -> Option<f32> {
        let mut x = self.bits.push(byte);
        for h in &mut self.halves {
            x = h.push(x)?;
        }
        Some(x)
    }
}

/// Wraps a DSD decoder (DoP frames) and outputs f32 PCM.
pub struct DsdPcmDecoder {
    inner: Box<dyn Decoder>,
    chains: Vec<Chain>,
    dsd_rate: u32,
    out_rate: u32,
    /// Output samples of each channel not yet interleaved.
    pending: Vec<Vec<f32>>,
}

impl DsdPcmDecoder {
    /// `inner` must produce DoP frames (`spec().is_dsd_dop`).
    pub fn new(inner: Box<dyn Decoder>) -> Self {
        let spec = inner.spec();
        let dsd_rate = spec.rate * 16;
        let ch = spec.channels as usize;
        DsdPcmDecoder {
            inner,
            chains: (0..ch).map(|_| Chain::new(dsd_rate)).collect(),
            dsd_rate,
            out_rate: out_rate(dsd_rate).0,
            pending: vec![Vec::new(); ch],
        }
    }

    fn reset(&mut self) {
        self.chains = (0..self.chains.len())
            .map(|_| Chain::new(self.dsd_rate))
            .collect();
        self.pending.iter_mut().for_each(Vec::clear);
    }
}

impl Decoder for DsdPcmDecoder {
    fn spec(&self) -> OutputSpec {
        OutputSpec {
            rate: self.out_rate,
            channels: self.chains.len() as u8,
            bits: 24,
            is_dsd_dop: false,
        }
    }

    fn duration_secs(&self) -> Option<f64> {
        self.inner.duration_secs()
    }

    fn meta(&self) -> &TrackMeta {
        self.inner.meta()
    }

    fn next_chunk(&mut self, max_frames: usize) -> Result<Option<ChunkData>> {
        let ch = self.chains.len().max(1);
        // DoP frames per output frame: 2 bytes per DoP frame, 8 bits per byte.
        let ratio = ((self.dsd_rate / 16) / self.out_rate.max(1)).max(1) as usize;
        while self.pending[0].len() < max_frames {
            let Some(chunk) = self.inner.next_chunk(max_frames * ratio)? else {
                break;
            };
            let ChunkData::I24Dop(v) = chunk else {
                // Not DSD after all: pass it through untouched.
                return Ok(Some(chunk));
            };
            for frame in v.chunks_exact(ch) {
                for (c, &s) in frame.iter().enumerate() {
                    for byte in [(s >> 8) as u8, s as u8] {
                        if let Some(x) = self.chains[c].push(byte) {
                            self.pending[c].push(x);
                        }
                    }
                }
            }
        }
        let frames = self.pending.iter().map(Vec::len).min().unwrap_or(0);
        if frames == 0 {
            return Ok(None);
        }
        let take = frames.min(max_frames);
        let mut out = Vec::with_capacity(take * ch);
        for f in 0..take {
            for p in &self.pending {
                out.push(p[f]);
            }
        }
        for p in &mut self.pending {
            p.drain(..take);
        }
        Ok(Some(ChunkData::F32(out)))
    }

    fn seek(&mut self, secs: f64) -> Result<()> {
        self.inner.seek(secs)?;
        self.reset();
        Ok(())
    }
}

#[cfg(test)]
#[path = "dsd_pcm_tests.rs"]
mod tests;
