//! Parametric equalizer: cascaded "peaking EQ" biquads (RBJ cookbook),
//! applied to the f32 PCM before the volume gain (so on local DAC and "Play here").
//!
//! The engine thread builds the [`EqChain`] inside [`EqConfig`] whenever the
//! EQ settings or stream format change, and computes `is_flat` once per version.
//! The audio callback only swaps the pre-built chain via [`EqProcessor::sync`],
//! performing zero heap allocations and zero deallocations on the RT thread (#605).

/// Q of the "peaking" bands (≈ 1 octave wide).
pub const EQ_BAND_Q: f32 = 1.0;

/// A biquad (direct form I): y = b0*x + b1*x1 + b2*x2 - a1*y1 - a2*y2.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct Biquad {
    pub b0: f32,
    pub b1: f32,
    pub b2: f32,
    pub a1: f32,
    pub a2: f32,
    x1: f32,
    x2: f32,
    y1: f32,
    y2: f32,
}

impl Biquad {
    /// RBJ "peaking EQ" filter: gain `gain_db` at `freq_hz`, given Q, `sample_rate` rate.
    pub fn peaking(freq_hz: f32, gain_db: f32, q: f32, sample_rate: f32) -> Self {
        let a = 10f32.powf(gain_db / 40.0);
        let w0 = 2.0 * std::f32::consts::PI * freq_hz / sample_rate;
        let alpha = w0.sin() / (2.0 * q.max(1e-3));
        let cos_w0 = w0.cos();
        let a0 = 1.0 + alpha / a;
        let b0 = (1.0 + alpha * a) / a0;
        let b1 = (-2.0 * cos_w0) / a0;
        let b2 = (1.0 - alpha * a) / a0;
        let a1 = (-2.0 * cos_w0) / a0;
        let a2 = (1.0 - alpha / a) / a0;
        Biquad {
            b0,
            b1,
            b2,
            a1,
            a2,
            ..Default::default()
        }
    }

    #[inline]
    pub fn process(&mut self, x: f32) -> f32 {
        let y = self.b0 * x + self.b1 * self.x1 + self.b2 * self.x2
            - self.a1 * self.y1
            - self.a2 * self.y2;
        self.x2 = self.x1;
        self.x1 = x;
        self.y2 = self.y1;
        self.y1 = y;
        y
    }

    pub fn reset(&mut self) {
        self.x1 = 0.0;
        self.x2 = 0.0;
        self.y1 = 0.0;
        self.y2 = 0.0;
    }
}

/// Band parameters, pushed by the settings.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct EqBandParams {
    pub freq_hz: u32,
    pub gain_db: f32,
}

/// Shared EQ config (hot-updated on the engine thread).
///
/// The biquad chain and flat flag are pre-computed off the audio thread on every
/// config or stream-format update; the audio callback only swaps the ready chain
/// and parks the previous one in `retired` for the engine thread to drop (#605).
#[derive(Debug, Clone)]
pub struct EqConfig {
    enabled: bool,
    bands: Vec<EqBandParams>,
    /// Incremented at each rebuild of the chain.
    version: u64,
    sample_rate: u32,
    channels: usize,
    /// True when disabled or when no band alters the signal (computed once per version).
    flat: bool,
    /// Pre-built chain waiting to be swapped into the audio thread (`Some(None)` = flat/bypass).
    pending: Option<Option<EqChain>>,
    /// Previous chain handed back by the audio thread so deallocation happens off-RT.
    retired: Option<EqChain>,
}

impl Default for EqConfig {
    fn default() -> Self {
        Self {
            enabled: false,
            bands: Vec::new(),
            version: 0,
            sample_rate: 0,
            channels: 0,
            flat: true,
            pending: None,
            retired: None,
        }
    }
}

impl EqConfig {
    /// Builds an EQ config already prepared for a stream at `sample_rate` and `channels`.
    pub fn for_stream(
        enabled: bool,
        bands: Vec<EqBandParams>,
        sample_rate: u32,
        channels: usize,
    ) -> Self {
        let mut cfg = Self {
            enabled,
            bands,
            sample_rate,
            channels: channels.max(1),
            ..Self::default()
        };
        cfg.rebuild();
        cfg
    }

    /// Updates `enabled` and `bands` and rebuilds the chain on the engine thread.
    pub fn set_params(&mut self, enabled: bool, bands: Vec<EqBandParams>) {
        self.enabled = enabled;
        self.bands = bands;
        self.rebuild();
    }

    /// Updates `enabled` only and rebuilds the chain on the engine thread.
    pub fn set_enabled(&mut self, enabled: bool) {
        self.enabled = enabled;
        self.rebuild();
    }

    /// Prepares a fresh pending chain for a newly opened stream format.
    pub fn prepare_for_stream(&mut self, sample_rate: u32, channels: usize) {
        self.sample_rate = sample_rate;
        self.channels = channels.max(1);
        self.rebuild();
    }

    /// True if the current EQ version is a bit-exact bypass (computed once per version).
    pub fn is_flat(&self) -> bool {
        self.flat
    }

    pub fn is_enabled(&self) -> bool {
        self.enabled
    }

    pub fn bands(&self) -> &[EqBandParams] {
        &self.bands
    }

    pub fn version(&self) -> u64 {
        self.version
    }

    fn rebuild(&mut self) {
        // Drop any chain retired by the audio thread here (on the engine thread).
        self.retired = None;
        let raw_flat = !self.enabled || self.bands.iter().all(|b| b.gain_db.abs() < 1e-6);
        let chain = if raw_flat || self.sample_rate == 0 {
            None
        } else {
            let c = EqChain::new(&self.bands, self.sample_rate, self.channels);
            if c.is_flat() { None } else { Some(c) }
        };
        self.flat = chain.is_none();
        self.pending = Some(chain);
        self.version += 1;
    }

    /// Swaps a pre-built pending chain into `current` with zero allocation and
    /// zero deallocation on the audio thread (`self.retired` is `None` because
    /// `rebuild` always clears it before publishing `self.pending`).
    pub(crate) fn swap_pending(&mut self, current: &mut Option<EqChain>) {
        if let Some(mut next) = self.pending.take() {
            std::mem::swap(current, &mut next);
            self.retired = next;
        }
    }
}

/// Biquad chain: one instance per band and per audio channel.
#[derive(Debug, Clone)]
pub struct EqChain {
    channels: usize,
    /// `bands[band][channel]`
    bands: Vec<Vec<Biquad>>,
}

impl EqChain {
    /// Builds the chain for `sample_rate` and `channels`.
    /// Bands with zero gain (< 1e-6 dB) or beyond Nyquist are ignored.
    pub fn new(bands: &[EqBandParams], sample_rate: u32, channels: usize) -> Self {
        let channels = channels.max(1);
        let nyquist = sample_rate as f32 / 2.0;
        let mut chain_bands = Vec::new();
        for b in bands {
            if b.gain_db.abs() < 1e-6 || b.freq_hz as f32 >= nyquist {
                continue;
            }
            let f0 = (b.freq_hz as f32).min(nyquist * 0.98);
            let mut per_ch = Vec::with_capacity(channels);
            for _ in 0..channels {
                per_ch.push(Biquad::peaking(
                    f0,
                    b.gain_db,
                    EQ_BAND_Q,
                    sample_rate as f32,
                ));
            }
            chain_bands.push(per_ch);
        }
        EqChain {
            channels,
            bands: chain_bands,
        }
    }

    /// True if no band is active (rendering = identity).
    pub fn is_flat(&self) -> bool {
        self.bands.is_empty()
    }

    pub fn channels(&self) -> usize {
        self.channels
    }

    /// Processes one sample of channel `ch`.
    #[inline]
    pub fn process_sample(&mut self, ch: usize, x: f32) -> f32 {
        let mut y = x;
        let ch = ch.min(self.channels - 1);
        for band in &mut self.bands {
            y = band[ch].process(y);
        }
        y
    }

    /// Processes an interleaved buffer (all channels).
    pub fn process(&mut self, samples: &mut [f32]) {
        let ch = self.channels;
        for (i, s) in samples.iter_mut().enumerate() {
            *s = self.process_sample(i % ch, *s);
        }
    }

    pub fn reset(&mut self) {
        for band in &mut self.bands {
            for b in band {
                b.reset();
            }
        }
    }
}

/// Processor held on the audio thread: swaps in chains pre-built by the engine
/// via [`EqConfig`], with no allocation or flat-check per sample (#605).
#[derive(Debug, Default)]
pub struct EqProcessor {
    chain: Option<EqChain>,
}

impl EqProcessor {
    pub fn new() -> Self {
        Self::default()
    }

    /// Adopts any pending pre-built chain from `cfg` without allocating or freeing.
    #[inline]
    pub fn sync(&mut self, cfg: &mut EqConfig) {
        cfg.swap_pending(&mut self.chain);
    }

    /// Applies the active EQ chain to one sample of channel `ch`; identity if flat/disabled.
    #[inline]
    pub fn process(&mut self, ch: usize, x: f32) -> f32 {
        match self.chain.as_mut() {
            Some(chain) => chain.process_sample(ch, x),
            None => x,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sine(freq: f32, sr: u32, n: usize) -> Vec<f32> {
        (0..n)
            .map(|i| (2.0 * std::f32::consts::PI * freq * i as f32 / sr as f32).sin() * 0.5)
            .collect()
    }

    fn rms(v: &[f32]) -> f32 {
        (v.iter().map(|s| s * s).sum::<f32>() / v.len() as f32).sqrt()
    }

    #[test]
    fn biquad_gain_nul_est_identite() {
        let mut b = Biquad::peaking(1000.0, 0.0, 1.0, 44100.0);
        for x in [0.1, -0.7, 0.3, 0.9, -0.2] {
            let y = b.process(x);
            assert!(
                (y - x).abs() < 1e-5,
                "gain 0 doit être transparent: {x} -> {y}"
            );
        }
    }

    #[test]
    fn chaine_plate_est_identite() {
        let bands = vec![
            EqBandParams {
                freq_hz: 100,
                gain_db: 0.0,
            },
            EqBandParams {
                freq_hz: 1000,
                gain_db: 0.0,
            },
        ];
        let mut chain = EqChain::new(&bands, 44100, 2);
        assert!(chain.is_flat());
        let mut buf = sine(1000.0, 44100, 512);
        let orig = buf.clone();
        chain.process(&mut buf);
        for (a, b) in orig.iter().zip(buf.iter()) {
            assert_eq!(a, b);
        }
    }

    #[test]
    fn peaking_applique_le_gain_a_la_frequence() {
        let sr = 44100;
        let bands = vec![EqBandParams {
            freq_hz: 1000,
            gain_db: 6.0,
        }];
        let mut chain = EqChain::new(&bands, sr, 1);
        assert!(!chain.is_flat());
        let input = sine(1000.0, sr, sr as usize); // 1 s
        let mut out = input.clone();
        chain.process(&mut out);
        // we ignore the transient (1/4 s): RMS ratio = 10^(6/20) ≈ 1.995
        let ratio = rms(&out[sr as usize / 4..]) / rms(&input[sr as usize / 4..]);
        let expected = 10f32.powf(6.0 / 20.0);
        assert!(
            (ratio - expected).abs() / expected < 0.05,
            "ratio {ratio} attendu {expected}"
        );
    }

    #[test]
    fn peaking_laisse_les_autres_frequences() {
        let sr = 44100;
        let bands = vec![EqBandParams {
            freq_hz: 1000,
            gain_db: 12.0,
        }];
        let mut chain = EqChain::new(&bands, sr, 1);
        let input = sine(100.0, sr, sr as usize);
        let mut out = input.clone();
        chain.process(&mut out);
        let ratio = rms(&out[sr as usize / 4..]) / rms(&input[sr as usize / 4..]);
        assert!(
            (0.95..1.05).contains(&ratio),
            "100 Hz ne devrait presque pas bouger avec +12 dB à 1 kHz: ratio {ratio}"
        );
    }

    #[test]
    fn stereo_entreleave_les_deux_canaux_identicos() {
        let sr = 48000;
        let bands = vec![EqBandParams {
            freq_hz: 500,
            gain_db: -8.0,
        }];
        let mut chain = EqChain::new(&bands, sr, 2);
        assert_eq!(chain.channels(), 2);
        let mono = sine(500.0, sr, 2048);
        let mut interleaved: Vec<f32> = Vec::with_capacity(mono.len() * 2);
        for s in &mono {
            interleaved.push(*s);
            interleaved.push(*s);
        }
        chain.process(&mut interleaved);
        for i in 0..mono.len() {
            assert_eq!(interleaved[2 * i], interleaved[2 * i + 1]);
        }
        // -8 dB at 500 Hz on a 500 Hz sine: ratio ≈ 10^(-8/20) ≈ 0.398
        let ratio = rms(&interleaved[mono.len() / 2..]) / rms(&mono[mono.len() / 4..]);
        let expected = 10f32.powf(-8.0 / 20.0);
        assert!((ratio - expected).abs() / expected < 0.1);
    }

    #[test]
    fn bande_au_dela_de_nyquist_ignoree() {
        let bands = vec![EqBandParams {
            freq_hz: 30000,
            gain_db: 10.0,
        }];
        let chain = EqChain::new(&bands, 44100, 2);
        assert!(chain.is_flat());
    }

    #[test]
    fn processeur_reconstruit_a_chaud() {
        let sr = 44100;
        let bands_pos = vec![EqBandParams {
            freq_hz: 1000,
            gain_db: 6.0,
        }];
        let mut cfg = EqConfig::for_stream(false, bands_pos.clone(), sr, 2);
        let mut p = EqProcessor::new();
        // disabled -> flat and identity
        assert!(cfg.is_flat());
        p.sync(&mut cfg);
        assert_eq!(p.process(0, 0.5), 0.5);
        // enabled -> pre-built chain swapped in
        cfg.set_enabled(true);
        assert!(!cfg.is_flat());
        p.sync(&mut cfg);
        let y = p.process(0, 0.5);
        // on the first sample the output is b0*x (zero state)
        assert!(y != 0.5);
        // params change -> new pre-built chain (state reset to zero)
        cfg.set_params(
            true,
            vec![EqBandParams {
                freq_hz: 1000,
                gain_db: -6.0,
            }],
        );
        p.sync(&mut cfg);
        let y2 = p.process(0, 0.5);
        let b = Biquad::peaking(1000.0, -6.0, EQ_BAND_Q, sr as f32);
        assert!(
            (y2 - b.b0 * 0.5).abs() < 1e-6,
            "rebuild attendu après changement de paramètres"
        );
        // stream rate change -> new chain prepared for 48 kHz
        cfg.prepare_for_stream(48000, 2);
        p.sync(&mut cfg);
        let y3 = p.process(0, 0.5);
        let b48 = Biquad::peaking(1000.0, -6.0, EQ_BAND_Q, 48000.0);
        assert!((y3 - b48.b0 * 0.5).abs() < 1e-6);
        // zero-gain bands -> flat computed once per version
        cfg.set_params(
            true,
            vec![EqBandParams {
                freq_hz: 1000,
                gain_db: 0.0,
            }],
        );
        assert!(cfg.is_flat());
        p.sync(&mut cfg);
        assert_eq!(p.process(0, 0.5), 0.5);
    }
}
