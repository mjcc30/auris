//! Sample rendering, sample format conversion, and gain calculation for
//! the cpal callback and exclusive WASAPI worker.

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicU8, AtomicU64, Ordering};

use auris_core::BrowserFrame;
use cpal::{I24, SizedSample};
use ringbuf::traits::Consumer;
use tokio::sync::broadcast;

use super::Cons;
use super::declick::Declick;
use crate::decoder::ChunkData;
use crate::dsd::dop_marker;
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

/// DSD silence: two 0x69 bytes, the payload of one DoP word.
const DSD_IDLE: i32 = 0x6969;

/// Maximum number of reusable `Arc<[f32]>` slots kept per stream for
/// "Play here" forwarding (covers the 128-frame broadcast channel + slack).
const MAX_BROWSER_POOL: usize = 136;

/// Pool of reusable `Arc<[f32]>` buffers for "Play here" PCM forwarding (#606).
///
/// Reuses slots whose `Arc::strong_count == 1` via `Arc::get_mut`, avoiding
/// per-callback `Vec` and `Arc` allocations in steady state.
#[derive(Default)]
pub(crate) struct BrowserPcmPool {
    slots: Vec<Arc<[f32]>>,
    cursor: usize,
}

impl BrowserPcmPool {
    /// Fills a reusable `Arc<[f32]>` of `len` samples and broadcasts it when
    /// at least one subscriber is connected.
    pub(crate) fn send(
        &mut self,
        browser_tx: &broadcast::Sender<BrowserFrame>,
        len: usize,
        fill: impl FnOnce(&mut [f32]),
    ) {
        if len == 0 || browser_tx.receiver_count() == 0 {
            return;
        }
        let pool_len = self.slots.len();
        for step in 0..pool_len {
            let idx = (self.cursor + step) % pool_len;
            if self.slots[idx].len() == len
                && let Some(slice) = Arc::get_mut(&mut self.slots[idx])
            {
                fill(slice);
                let _ = browser_tx.send(BrowserFrame::Pcm(Arc::clone(&self.slots[idx])));
                self.cursor = (idx + 1) % pool_len;
                return;
            }
        }
        if pool_len < MAX_BROWSER_POOL {
            let mut slot: Arc<[f32]> = std::iter::repeat_n(0.0f32, len).collect();
            if let Some(slice) = Arc::get_mut(&mut slot) {
                fill(slice);
            }
            let frame = BrowserFrame::Pcm(Arc::clone(&slot));
            self.slots.push(slot);
            self.cursor = 0;
            let _ = browser_tx.send(frame);
        } else if let Some(idx) = self
            .slots
            .iter_mut()
            .position(|s| Arc::get_mut(s).is_some())
        {
            let mut slot: Arc<[f32]> = std::iter::repeat_n(0.0f32, len).collect();
            if let Some(slice) = Arc::get_mut(&mut slot) {
                fill(slice);
            }
            let frame = BrowserFrame::Pcm(Arc::clone(&slot));
            self.slots[idx] = slot;
            self.cursor = (idx + 1) % self.slots.len();
            let _ = browser_tx.send(frame);
        }
    }
}

/// Per-stream state held by the audio thread across callback invocations (#604, #605, #606).
/// Keeps the active EQ chain, karaoke config, and reusable browser PCM pool locally
/// so the RT callback avoids blocking locks, panics, and per-callback heap allocations.
#[derive(Default)]
pub(crate) struct RenderState {
    pub(crate) stash: Option<Stash>,
    /// Generation of the chunk being played.
    generation: Option<u64>,
    declick: Declick,
    /// DoP stream: its gaps carry DSD silence, never PCM zeros (#826).
    dop: bool,
    /// DoP frames sent, gaps included: gives the marker of the next one.
    dop_frames: u64,
    /// Plays silence without consuming the ring.
    pub(crate) paused: bool,
    eq_proc: EqProcessor,
    karaoke_cfg: KaraokeCfg,
    browser_pool: BrowserPcmPool,
}

impl RenderState {
    pub(crate) fn new() -> Self {
        Self::default()
    }

    /// State of a stream just opened on a DAC: the sound fades in (#815).
    pub(crate) fn for_dac(rate: u32, dop: bool) -> Self {
        Self {
            dop,
            declick: Declick::after_silence(rate),
            ..Self::default()
        }
    }

    /// Fills whole frames with the silence this stream needs.
    fn silence<T: WriteOut>(&mut self, data: &mut [T], channels: usize) {
        if !self.dop {
            self.declick
                .silence(data, channels, |v| T::from_f32(v, 1.0));
            return;
        }
        for frame in data.chunks_mut(channels.max(1)) {
            frame.fill(T::from_dop24(
                (dop_marker(self.dop_frames) << 16) | DSD_IDLE,
                1.0,
            ));
            self.dop_frames += 1;
        }
    }

    /// Non-blocking refresh of the local DSP state; keeps the previous values
    /// when a writer holds either lock or if a lock is poisoned (#604, #605).
    pub(crate) fn refresh_dsp(
        &mut self,
        eq: &std::sync::RwLock<EqConfig>,
        karaoke: &std::sync::RwLock<KaraokeCfg>,
    ) {
        if let Ok(mut guard) = eq.try_write() {
            self.eq_proc.sync(&mut guard);
        }
        if let Ok(guard) = karaoke.try_read() {
            self.karaoke_cfg = *guard;
        }
    }

    /// Returns the locally cached karaoke config and EQ processor.
    pub(crate) fn dsp(&mut self) -> (KaraokeCfg, &mut EqProcessor) {
        (self.karaoke_cfg, &mut self.eq_proc)
    }

    /// Returns the locally cached karaoke config, EQ processor, and browser PCM pool.
    pub(crate) fn dsp_and_pool(&mut self) -> (KaraokeCfg, &mut EqProcessor, &mut BrowserPcmPool) {
        (self.karaoke_cfg, &mut self.eq_proc, &mut self.browser_pool)
    }
}

/// Fills `data` (size = frames * output channels) from the ring of
/// chunks: f32/DoP -> T conversion, parametric EQ, gain, channel
/// adaptation, "Play here" forward to the browser. Returns the number of
/// decoded frames written (`data` is always filled with silence on underrun,
/// without counting silence as played).
/// Shared between the cpal callback (shared mode) and the exclusive WASAPI worker.
/// Real-time safe with respect to locks and panics: no blocking lock, no unwrap/expect.
#[allow(clippy::too_many_arguments)]
pub(crate) fn render_samples<T: WriteOut>(
    data: &mut [T],
    state: &mut RenderState,
    cons: &mut Cons,
    generation: &AtomicU64,
    src_channels: usize,
    out_channels: usize,
    eq: &std::sync::RwLock<EqConfig>,
    karaoke: &std::sync::RwLock<KaraokeCfg>,
    gain: f32,
    forward_browser: bool,
    out_mode: &AtomicU8,
    browser_tx: &broadcast::Sender<BrowserFrame>,
    frames_out: &AtomicU64,
) -> u64 {
    state.refresh_dsp(eq, karaoke);
    let src_ch = src_channels.max(1);
    let cur_gen = generation.load(Ordering::Relaxed);
    // seek, stop or track change: the rest of the old chunk must not be heard
    if state.generation.is_some_and(|g| g != cur_gen) {
        state.stash = None;
    }
    let mut i = 0usize;
    let mut frames_written = 0u64;
    if state.paused {
        state.silence(data, out_channels);
        i = data.len();
    }
    while i < data.len() {
        if state.stash.is_none() {
            match cons.try_pop() {
                Some(chunk) if chunk.generation == cur_gen => {
                    if state
                        .generation
                        .replace(cur_gen)
                        .is_some_and(|g| g != cur_gen)
                    {
                        state.declick.cut();
                    }
                    state.stash = Some(match chunk.data {
                        ChunkData::F32(v) => Stash::F32(v, 0),
                        ChunkData::I24Dop(v) => Stash::Dop(v, 0),
                    });
                }
                Some(_) => continue, // stale generation (seek)
                None => {
                    // underrun: fill with silence without counting frames as played
                    state.silence(&mut data[i..], out_channels);
                    i = data.len();
                }
            }
        }
        let karaoke_cfg = state.karaoke_cfg;
        let eq_proc = &mut state.eq_proc;
        let done = match &mut state.stash {
            Some(Stash::F32(v, off)) => {
                let frames = v.len() / src_ch;
                while *off / src_ch < frames && i < data.len() {
                    let f = *off / src_ch;
                    // #814: karaoke + EQ run once per SOURCE channel (as on
                    // "Play here" and the CamillaDSP pipe), not once per output
                    // channel — the filter state must advance once per source
                    // frame. Each filtered sample is then copied to every
                    // output channel that maps to its source channel
                    // (oc -> oc.min(src_ch - 1), non-decreasing, so the writes
                    // stay in interleaved order).
                    let mut oc = 0usize;
                    for ic in 0..src_ch {
                        // Karaoke + EQ before the volume gain
                        let s = dsp_sample(v, f, src_ch, ic, karaoke_cfg, eq_proc);
                        let last = if ic + 1 == src_ch {
                            out_channels
                        } else {
                            (ic + 1).min(out_channels)
                        };
                        while oc < last && i < data.len() {
                            data[i] = T::from_f32(state.declick.sound(oc, s * gain), 1.0);
                            i += 1;
                            oc += 1;
                        }
                        if i >= data.len() {
                            break;
                        }
                    }
                    state.declick.sound_frame_done();
                    *off += src_ch;
                    frames_written += 1;
                }
                // half a frame left at the end is dropped: waiting for it
                // would loop for ever (#1080)
                *off / src_ch >= frames
            }
            Some(Stash::Dop(v, off)) => {
                let frames = v.len() / src_ch;
                while *off / src_ch < frames && i < data.len() {
                    let f = *off / src_ch;
                    // the DSD bits go through untouched; the marker follows the
                    // stream, not the file, to alternate across gaps and seeks
                    let marker = dop_marker(state.dop_frames) << 16;
                    state.dop_frames += 1;
                    for oc in 0..out_channels {
                        if i >= data.len() {
                            break;
                        }
                        let ic = oc.min(src_ch - 1);
                        let bits = v[f * src_ch + ic] & 0xFFFF;
                        data[i] = T::from_dop24(marker | bits, gain);
                        i += 1;
                    }
                    *off += src_ch;
                    frames_written += 1;
                }
                *off / src_ch >= frames
            }
            None => true,
        };
        if done {
            state.stash = None;
        }
    }
    // "Play here": forward post-gain PCM to the browser using the reusable pool,
    // and silence the local DAC output (#606).
    if forward_browser && out_mode.load(Ordering::Relaxed) == 1 {
        state.browser_pool.send(browser_tx, data.len(), |dst| {
            for (out, s) in dst.iter_mut().zip(data.iter()) {
                *out = s.to_f32();
            }
        });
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
#[path = "render_tests.rs"]
mod tests;

#[cfg(test)]
#[path = "rt_alloc_tests.rs"]
mod rt_alloc_tests;

#[cfg(test)]
#[path = "declick_tests.rs"]
mod declick_tests;

#[cfg(test)]
#[path = "dop_gap_tests.rs"]
mod dop_gap_tests;

#[cfg(test)]
#[path = "render_frame_tests.rs"]
mod render_frame_tests;
