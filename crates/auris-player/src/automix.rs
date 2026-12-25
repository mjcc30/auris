//! Automix beat-matched (#120 → #121): on-board BPM detection (pure Rust,
//! no C dependency), crossfade planning aligned on the beat and
//! pitch-preserving tempo-stretch (WSOLA-style OLA) to bring the tempos closer.
//!
//! - [`estimate_bpm`]: energy (onset) stream + autocorrelation, range
//!   60–200 BPM ;
//! - [`plan_crossfade`]: fade duration = whole multiple of track A's beat
//!   (within the `max_ms` limit), tempo_ratio = bpm_B / bpm_A clamped to
//!   ±5 % (1.0 if deviation < 0.5 %);
//! - [`WsolaStream`] / [`wsola_stretch`]: time-stretch by overlap-add of
//!   non-resampled windows → the frequency (pitch) is preserved.

/// BPM range covered by the detection.
pub const MIN_BPM: f64 = 60.0;
pub const MAX_BPM: f64 = 200.0;
/// Analysis windows for BPM estimation (seconds of mono PCM analyzed).
pub const ANALYSIS_SECS: f64 = 20.0;
/// Tempo deviation below which we don't stretch (< 0.5 %).
pub const TEMPO_EPSILON: f64 = 0.005;
/// Max allowed tempo-stretch (±5 %).
pub const TEMPO_MAX_RATIO: f64 = 1.05;

/// Duration of one beat in milliseconds.
pub fn beat_ms(bpm: f64) -> f64 {
    60_000.0 / bpm.clamp(MIN_BPM, MAX_BPM)
}

/// BPM estimation via energy envelope + autocorrelation of the onset
/// stream. `samples` = mono PCM (or interleaved, we average the channels via
/// the envelope). Returns None if not enough audio.
pub fn estimate_bpm(samples: &[f32], rate: u32) -> Option<f64> {
    if rate == 0 || samples.len() < rate as usize {
        return None;
    }
    let hop = 512usize;
    let win = 1024usize;
    let mut env: Vec<f32> = Vec::with_capacity(samples.len() / hop);
    let mut i = 0;
    while i + win <= samples.len() {
        let e: f32 = samples[i..i + win].iter().map(|s| s * s).sum::<f32>() / win as f32;
        env.push(e);
        i += hop;
    }
    if env.len() < 32 {
        return None;
    }
    // onset stream: positive differences of the envelope
    let mut flux: Vec<f32> = Vec::with_capacity(env.len());
    let mut prev = env[0];
    for &e in &env[1..] {
        flux.push((e - prev).max(0.0));
        prev = e;
    }
    let fps = rate as f64 / hop as f64; // envelopes per second
    let min_lag = ((fps * 60.0 / MAX_BPM) as usize).max(2);
    let max_lag = ((fps * 60.0 / MIN_BPM) as usize).min(flux.len() / 2);
    if max_lag <= min_lag {
        return None;
    }
    let mean = flux.iter().sum::<f32>() as f64 / flux.len() as f64;
    let mut best_lag = min_lag;
    let mut best = 0.0f64;
    for lag in min_lag..=max_lag {
        let mut s = 0.0f64;
        for i in 0..flux.len() - lag {
            s += (flux[i] as f64 - mean) * (flux[i + lag] as f64 - mean);
        }
        if s > best {
            best = s;
            best_lag = lag;
        }
    }
    if best <= 0.0 {
        return None;
    }
    // parabolic interpolation around the peak
    let lag = if best_lag > min_lag && best_lag < max_lag {
        let y0 = {
            let mut s = 0.0f64;
            for i in 0..flux.len() - (best_lag - 1) {
                s += (flux[i] as f64 - mean) * (flux[i + best_lag - 1] as f64 - mean);
            }
            s
        };
        let y2 = {
            let mut s = 0.0f64;
            for i in 0..flux.len() - (best_lag + 1) {
                s += (flux[i] as f64 - mean) * (flux[i + best_lag + 1] as f64 - mean);
            }
            s
        };
        let denom = y0 - 2.0 * best + y2;
        if denom.abs() > 1e-9 {
            best_lag as f64 + 0.5 * (y0 - y2) / denom
        } else {
            best_lag as f64
        }
    } else {
        best_lag as f64
    };
    let bpm = 60.0 * fps / lag;
    Some(bpm.clamp(MIN_BPM, MAX_BPM))
}

/// Automix transition plan between two tracks.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct CrossfadePlan {
    /// Fade duration in ms (whole multiple of A's beat, ≤ max_ms).
    pub xf_ms: u64,
    /// Stretch factor to apply to B (bpm_B / bpm_A, clamped ±5 %).
    pub tempo_ratio: f64,
}

/// Computes the beat-matched crossfade: duration = largest whole multiple of
/// A's beat that fits in `max_ms`; tempo_ratio = bpm_B/bpm_A clamped.
pub fn plan_crossfade(bpm_a: f64, bpm_b: f64, max_ms: u64) -> CrossfadePlan {
    let max_ms = max_ms.min(12_000);
    let ba = bpm_a.clamp(MIN_BPM, MAX_BPM);
    let bb = bpm_b.clamp(MIN_BPM, MAX_BPM);
    let bm = beat_ms(ba);
    let beats = (max_ms as f64 / bm).floor().max(1.0);
    let xf_ms = ((beats * bm) as u64).min(max_ms);
    let raw = bb / ba;
    let tempo_ratio = if (raw - 1.0).abs() < TEMPO_EPSILON {
        1.0
    } else {
        raw.clamp(1.0 / TEMPO_MAX_RATIO, TEMPO_MAX_RATIO)
    };
    CrossfadePlan { xf_ms, tempo_ratio }
}

/// Hann window: with hop = win/2 the sum of the overlapping windows is
/// exactly 1 (COLA), so ratio 1.0 = unchanged signal in steady state.
fn hann(i: usize, win: usize) -> f32 {
    0.5 * (1.0 - (2.0 * std::f32::consts::PI * i as f32 / win as f32).cos())
}

/// Streaming pitch-preserving time-stretcher (OLA of non-resampled windows)
/// over interleaved samples. `ratio > 1` = longer output (tempo slowed down).
/// Windows, hops and positions count whole frames: a channel never lands on
/// another one, and no chunk ends in the middle of a frame (#1080).
pub struct WsolaStream {
    ratio: f64,
    channels: usize,
    /// Window, hops and read position, in frames.
    win: usize,
    hop_in: usize,
    hop_out_f: f64,
    in_pos: usize,
    input: Vec<f32>,
    out: Vec<f32>,
    /// Samples of `out` already pulled.
    out_read: usize,
    /// Output frame where the next window goes, counted from the start of the
    /// stream: what is before it is final.
    out_write_f: f64,
    /// Output frames dropped from the front of `out`.
    out_start: usize,
    /// Samples pushed and pulled: they give the length of the end.
    pushed: usize,
    pulled: usize,
}

impl WsolaStream {
    pub fn new(ratio: f64, channels: usize) -> Self {
        let ratio = ratio.clamp(0.5, 2.0);
        let win = 2048;
        let hop_in = win / 2;
        WsolaStream {
            ratio,
            channels: channels.max(1),
            win,
            hop_in,
            hop_out_f: hop_in as f64 * ratio,
            in_pos: 0,
            input: Vec::new(),
            out: Vec::new(),
            out_read: 0,
            out_write_f: 0.0,
            out_start: 0,
            pushed: 0,
            pulled: 0,
        }
    }

    pub fn push(&mut self, samples: &[f32]) {
        self.pushed += samples.len();
        self.input.extend_from_slice(samples);
    }

    /// No more input: the rest can be pulled, up to the length of all that was
    /// pushed, stretched.
    pub fn finish(&mut self) {
        let ch = self.channels;
        let total = ((self.pushed / ch) as f64 * self.ratio) as usize * ch;
        // two windows of silence bring the last input frames out
        self.input.resize(self.input.len() + 2 * self.win * ch, 0.0);
        self.produce();
        self.out
            .truncate(self.out_read + total.saturating_sub(self.pulled));
    }

    /// Drops all that is held (it comes from before a jump); the tempo stays.
    pub fn reset(&mut self) {
        *self = Self::new(self.ratio, self.channels);
    }

    /// Produces the OLA output as long as a full window is available.
    fn produce(&mut self) {
        let ch = self.channels;
        while (self.in_pos + self.win) * ch <= self.input.len() {
            let base = self.out_write_f as usize - self.out_start;
            let end = (base + self.win) * ch;
            if self.out.len() < end {
                self.out.resize(end, 0.0);
            }
            let window = &self.input[self.in_pos * ch..(self.in_pos + self.win) * ch];
            let frames = self.out[base * ch..end]
                .chunks_exact_mut(ch)
                .zip(window.chunks_exact(ch));
            for (i, (out, frame)) in frames.enumerate() {
                let gain = hann(i, self.win);
                for (o, s) in out.iter_mut().zip(frame) {
                    *o += s * gain;
                }
            }
            self.out_write_f += self.hop_out_f;
            self.in_pos += self.hop_in;
        }
        // periodic compaction
        if self.out_read > (1 << 16) {
            self.out.drain(..self.out_read);
            self.out_start += self.out_read / ch;
            self.out_read = 0;
            if self.in_pos > (1 << 16) {
                self.input.drain(..(self.in_pos - self.win) * ch);
                self.in_pos = self.win;
            }
        }
    }

    /// Returns up to `n` output samples, in whole frames (may be fewer if not
    /// enough input is buffered).
    pub fn pull(&mut self, n: usize) -> Vec<f32> {
        self.produce();
        let ch = self.channels;
        // the next window still adds to what comes after `out_write_f`
        let finished = self.out_write_f as usize - self.out_start;
        let ready = self.out.len().min(finished * ch);
        let k = ready.saturating_sub(self.out_read).min(n) / ch * ch;
        let out: Vec<f32> = self.out[self.out_read..self.out_read + k].to_vec();
        self.out_read += k;
        self.pulled += k;
        out
    }
}

/// Offline time-stretch of a full interleaved buffer (test + pre-computation).
pub fn wsola_stretch(input: &[f32], ratio: f64, channels: usize) -> Vec<f32> {
    if (ratio - 1.0).abs() < 1e-9 {
        return input.to_vec();
    }
    let mut s = WsolaStream::new(ratio, channels);
    s.push(input);
    s.finish();
    s.pull(usize::MAX)
}

#[cfg(test)]
#[path = "automix_tests.rs"]
mod frame_tests;

#[cfg(test)]
mod tests {
    use super::*;

    /// Synthetic track: pulses every `beat` seconds (click track).
    fn click_track(rate: u32, bpm: f64, secs: f64) -> Vec<f32> {
        let n = (rate as f64 * secs) as usize;
        let mut v = vec![0.0f32; n];
        let beat = 60.0 / bpm;
        let mut t = 0.1f64;
        while t < secs {
            let i = (t * rate as f64) as usize;
            for k in 0..64.min(n - i) {
                v[i + k] = 1.0 - k as f32 / 64.0;
            }
            t += beat;
        }
        v
    }

    #[test]
    fn bpm_click_120_et_90() {
        let rate = 44100;
        let b120 = estimate_bpm(&click_track(rate, 120.0, 20.0), rate).unwrap();
        assert!((b120 - 120.0).abs() < 2.0, "bpm 120 attendu, eu {b120}");
        let b90 = estimate_bpm(&click_track(rate, 90.0, 20.0), rate).unwrap();
        assert!((b90 - 90.0).abs() < 2.0, "bpm 90 attendu, eu {b90}");
    }

    #[test]
    fn bpm_silence_none() {
        let v = vec![0.0f32; 44100 * 5];
        assert!(estimate_bpm(&v, 44100).is_none());
        assert!(estimate_bpm(&v[..100], 44100).is_none());
    }

    #[test]
    fn plan_duree_multiple_de_la_beat() {
        // 120 BPM -> beat 500 ms ; max 8000 ms -> 16 beats = 8000 ms
        let p = plan_crossfade(120.0, 124.0, 8000);
        assert_eq!(p.xf_ms, 8000);
        assert!((p.tempo_ratio - 124.0 / 120.0).abs() < 1e-9);
        // max 3000 ms -> 6 beats = 3000 ms
        let p = plan_crossfade(120.0, 120.0, 3000);
        assert_eq!(p.xf_ms, 3000);
        assert_eq!(p.tempo_ratio, 1.0);
        // 90 BPM -> beat 666.67 ms ; max 2000 -> 3 beats = 2000 ms
        let p = plan_crossfade(90.0, 90.0, 2000);
        assert_eq!(p.xf_ms, 2000);
        // tempo clamped to ±5 %
        let p = plan_crossfade(120.0, 240.0, 4000);
        assert!((p.tempo_ratio - 1.05).abs() < 1e-9);
        let p = plan_crossfade(120.0, 60.0, 4000);
        assert!((p.tempo_ratio - 1.0 / 1.05).abs() < 1e-9);
        // deviation < 0.5 % -> no stretch
        let p = plan_crossfade(120.0, 120.4, 4000);
        assert_eq!(p.tempo_ratio, 1.0);
        // cap 12 s
        let p = plan_crossfade(60.0, 60.0, 60_000);
        assert!(p.xf_ms <= 12_000);
    }

    fn sine(rate: u32, freq: f64, secs: f64) -> Vec<f32> {
        let n = (rate as f64 * secs) as usize;
        (0..n)
            .map(|i| (2.0 * std::f64::consts::PI * freq * i as f64 / rate as f64).sin() as f32)
            .collect()
    }

    /// Frequency via rising edges of a Schmitt trigger (hysteresis):
    /// insensitive to the amplitude ripple of the overlap-add. Median of the periods.
    fn schmitt_freq(v: &[f32], rate: u32) -> f64 {
        let peak = v.iter().fold(0.0f32, |m, &x| m.max(x.abs()));
        let h = peak * 0.3;
        let mut state_low = true;
        let mut edges: Vec<usize> = Vec::new();
        for (i, &x) in v.iter().enumerate() {
            if state_low && x > h {
                state_low = false;
                edges.push(i);
            } else if !state_low && x < -h {
                state_low = true;
            }
        }
        if edges.len() < 2 {
            return 0.0;
        }
        let mut periods: Vec<usize> = edges.windows(2).map(|e| e[1] - e[0]).collect();
        periods.sort_unstable();
        let med = periods[periods.len() / 2] as f64;
        rate as f64 / med
    }

    #[test]
    fn stretch_conserve_la_frequence_a_1pct() {
        let rate = 44100;
        let s = sine(rate, 440.0, 2.0);
        for ratio in [1.05, 0.95] {
            let out = wsola_stretch(&s, ratio, 1);
            // expected duration = duration * ratio (± 2 %)
            let expected = s.len() as f64 * ratio;
            assert!(
                (out.len() as f64 - expected).abs() / expected < 0.02,
                "ratio {ratio}: len {} vs attendu {}",
                out.len(),
                expected as usize
            );
            // frequency measured in the middle (steady state): ± 1 %
            let mid = &out[out.len() / 4..3 * out.len() / 4];
            let f = schmitt_freq(mid, rate);
            assert!(
                (f - 440.0).abs() / 440.0 < 0.01,
                "ratio {ratio}: freq {f} Hz vs 440"
            );
        }
    }

    #[test]
    fn stream_ratio_1_identique() {
        let s = sine(44100, 440.0, 0.5);
        let out = wsola_stretch(&s, 1.0, 1);
        assert_eq!(out.len(), s.len());
        assert_eq!(out, s);
    }
}
