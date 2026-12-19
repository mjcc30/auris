//! Short fades around silence (#815): an abrupt jump between sound and silence
//! is heard as a click on the DAC.

/// Fade length, in seconds.
pub(super) const FADE_SECS: f32 = 0.005;

/// shortcut: channels past the 8th are not faded, raise it if a DAC has more.
const MAX_CHANNELS: usize = 8;

/// While no fade is running, samples go through untouched (bit-perfect).
pub(super) struct Declick {
    /// Fade step per frame.
    step: f32,
    /// Fade-in level of the current sound (1 = full).
    level: f32,
    /// Fade-out level of the sound that was cut, held at `from`.
    tail: f32,
    from: [f32; MAX_CHANNELS],
    last: [f32; MAX_CHANNELS],
    silent: bool,
}

impl Default for Declick {
    fn default() -> Self {
        Self {
            step: 1.0 / 256.0,
            level: 1.0,
            tail: 0.0,
            from: [0.0; MAX_CHANNELS],
            last: [0.0; MAX_CHANNELS],
            silent: false,
        }
    }
}

impl Declick {
    /// A stream that has not played anything yet: its first sound fades in.
    pub(super) fn after_silence(rate: u32) -> Self {
        Self {
            step: (1.0 / (rate as f32 * FADE_SECS)).min(1.0),
            level: 0.0,
            silent: true,
            ..Self::default()
        }
    }

    /// The sound stops or is replaced: fades out from the last sample heard.
    pub(super) fn cut(&mut self) {
        self.from = self.last;
        self.tail = 1.0;
        self.level = 0.0;
    }

    /// Next sample (after gain) of channel `ch`.
    pub(super) fn sound(&mut self, ch: usize, sample: f32) -> f32 {
        let Some(last) = self.last.get_mut(ch) else {
            return sample;
        };
        *last = if self.level >= 1.0 && self.tail <= 0.0 {
            sample
        } else {
            sample * self.level + self.from[ch] * self.tail
        };
        *last
    }

    /// Ends a frame of sound.
    pub(super) fn sound_frame_done(&mut self) {
        self.silent = false;
        self.level = (self.level + self.step).min(1.0);
        self.tail = (self.tail - self.step).max(0.0);
    }

    /// Fills whole frames with silence, through `write(sample, value)`.
    pub(super) fn silence<T>(&mut self, data: &mut [T], channels: usize, write: impl Fn(f32) -> T) {
        if !std::mem::replace(&mut self.silent, true) {
            self.cut();
        }
        for frame in data.chunks_mut(channels.max(1)) {
            for (ch, out) in frame.iter_mut().enumerate() {
                let held = self.from.get(ch).map_or(0.0, |v| v * self.tail);
                if let Some(last) = self.last.get_mut(ch) {
                    *last = held;
                }
                *out = write(held);
            }
            self.tail = (self.tail - self.step).max(0.0);
        }
    }
}
