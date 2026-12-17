use std::io::Cursor;

use super::*;
use crate::dsd::DsdDecoder;

/// `secs` of a sine at `amp` (full scale = 1) through a first-order
/// sigma-delta modulator, as DSD bytes with the oldest bit in bit 7.
fn sdm_bytes(dsd_rate: u32, freq: f64, amp: f64, secs: f64) -> Vec<u8> {
    let n = (f64::from(dsd_rate) * secs) as usize / 8 * 8;
    let mut out = vec![0u8; n / 8];
    let mut acc = 0.0;
    for i in 0..n {
        let x = amp * (2.0 * std::f64::consts::PI * freq * i as f64 / f64::from(dsd_rate)).sin();
        let bit = acc + x >= 0.0;
        acc += x - if bit { 1.0 } else { -1.0 };
        if bit {
            out[i / 8] |= 0x80 >> (i % 8);
        }
    }
    out
}

fn convert(dsd_rate: u32, bytes: &[u8]) -> Vec<f32> {
    let mut chain = Chain::new(dsd_rate);
    bytes.iter().filter_map(|&b| chain.push(b)).collect()
}

/// Amplitude of `freq` in `x` (rate `rate`), and the RMS of what is left
/// once that sine is removed.
fn tone_and_residual(x: &[f32], rate: u32, freq: f64) -> (f64, f64) {
    let w = 2.0 * std::f64::consts::PI * freq / f64::from(rate);
    let n = x.len() as f64;
    let (mut i, mut q) = (0.0, 0.0);
    for (k, &v) in x.iter().enumerate() {
        i += f64::from(v) * (w * k as f64).cos();
        q += f64::from(v) * (w * k as f64).sin();
    }
    let (a, b) = (2.0 * i / n, 2.0 * q / n);
    let res: f64 = x
        .iter()
        .enumerate()
        .map(|(k, &v)| {
            let e = f64::from(v) - a * (w * k as f64).cos() - b * (w * k as f64).sin();
            e * e
        })
        .sum::<f64>()
        / n;
    (a.hypot(b), res.sqrt())
}

#[test]
fn every_dsd_rate_lands_on_88_2_khz_753() {
    assert_eq!(out_rate(2_822_400), (88_200, 2)); // DSD64
    assert_eq!(out_rate(5_644_800), (88_200, 3)); // DSD128
    assert_eq!(out_rate(11_289_600), (88_200, 4)); // DSD256
    assert_eq!(out_rate(22_579_200), (88_200, 5)); // DSD512
    assert_eq!(out_rate(3_072_000), (96_000, 2)); // 48 kHz family
}

#[test]
fn a_dsd_sine_comes_out_as_the_same_pcm_sine_at_every_rate_753() {
    for dsd_rate in [2_822_400, 5_644_800, 11_289_600, 22_579_200] {
        let pcm = convert(dsd_rate, &sdm_bytes(dsd_rate, 1000.0, 0.5, 0.25));
        let rate = out_rate(dsd_rate).0;
        // Skip the filters' warm-up (a few ms).
        let steady = &pcm[pcm.len() / 4..];
        let (amp, residual) = tone_and_residual(steady, rate, 1000.0);
        assert!(
            (amp - 0.5).abs() < 0.02,
            "DSD{}: amplitude {amp}",
            dsd_rate / 44_100
        );
        let snr = 20.0 * (amp / std::f64::consts::SQRT_2 / residual).log10();
        assert!(snr > 40.0, "DSD{}: SNR {snr:.1} dB", dsd_rate / 44_100);
    }
}

#[test]
fn dsd_idle_pattern_is_silence_753() {
    let pcm = convert(2_822_400, &vec![0x69; 2_822_400 / 8 / 10]);
    let peak = pcm[pcm.len() / 2..]
        .iter()
        .fold(0f32, |m, v| m.max(v.abs()));
    assert!(peak < 1e-3, "idle pattern peak {peak}");
}

fn dsf(rate: u32, data_per_channel: &[u8]) -> Vec<u8> {
    let block = 4096usize;
    // DSF stores the oldest bit in bit 0: reverse the test bytes.
    let rev: Vec<u8> = data_per_channel.iter().map(|b| b.reverse_bits()).collect();
    let mut data = Vec::new();
    for chunk in rev.chunks(block) {
        let mut b = chunk.to_vec();
        b.resize(block, 0x96); // 0x69 reversed
        data.extend_from_slice(&b);
        data.extend_from_slice(&b);
    }
    let samples = data_per_channel.len() as u64 * 8;
    let mut v = Vec::new();
    v.extend_from_slice(b"DSD ");
    v.extend_from_slice(&28u64.to_le_bytes());
    v.extend_from_slice(&0u64.to_le_bytes());
    v.extend_from_slice(&0u64.to_le_bytes());
    v.extend_from_slice(b"fmt ");
    v.extend_from_slice(&52u64.to_le_bytes());
    for x in [1u32, 0, 2, 2, rate, 1] {
        v.extend_from_slice(&x.to_le_bytes());
    }
    v.extend_from_slice(&samples.to_le_bytes());
    v.extend_from_slice(&(block as u32).to_le_bytes());
    v.extend_from_slice(&0u32.to_le_bytes());
    v.extend_from_slice(b"data");
    v.extend_from_slice(&((data.len() + 12) as u64).to_le_bytes());
    v.extend_from_slice(&data);
    v
}

#[test]
fn wrapped_dsf_decoder_outputs_stereo_pcm_of_the_track_length_753() {
    let rate = 5_644_800; // DSD128
    let bytes = sdm_bytes(rate, 1000.0, 0.5, 0.5);
    let inner = DsdDecoder::new(
        Box::new(Cursor::new(dsf(rate, &bytes))),
        TrackMeta::default(),
    )
    .unwrap();
    let mut dec = DsdPcmDecoder::new(Box::new(inner));
    let spec = dec.spec();
    assert_eq!(
        (spec.rate, spec.channels, spec.is_dsd_dop),
        (88_200, 2, false)
    );
    let mut left = Vec::new();
    while let Some(chunk) = dec.next_chunk(4096).unwrap() {
        let ChunkData::F32(v) = chunk else {
            panic!("DoP frames came out of the PCM converter")
        };
        left.extend(v.iter().step_by(2));
    }
    // 0.5 s at 88.2 kHz, give or take one DoP block of padding.
    assert!(
        (left.len() as i64 - 44_100).abs() < 2_000,
        "{} frames",
        left.len()
    );
    let (amp, _) = tone_and_residual(&left[left.len() / 4..left.len() * 3 / 4], 88_200, 1000.0);
    assert!((amp - 0.5).abs() < 0.02, "amplitude {amp}");
}
