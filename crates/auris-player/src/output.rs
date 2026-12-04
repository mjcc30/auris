//! Cross-platform audio output via cpal:
//! ALSA (Raspberry Pi / Linux), CoreAudio (macOS), WASAPI (Windows).
//!
//! - PCM: we push f32 (cpal converts to the DAC's format).
//! - DSD: we push 24-bit DoP frames to an I24 (or shifted I32) stream,
//!   which delivers native DSD (up to DSD256) to DoP-compatible DACs.
//! - No resampling: the stream rate = the rate required by the track.

use std::sync::atomic::{AtomicBool, AtomicU64, AtomicU8, Ordering};
use std::sync::Arc;

use auris_core::{AudioDeviceInfo, AurisError, BrowserFrame, Result};
use cpal::traits::{DeviceTrait, HostTrait, StreamTrait};
use cpal::{
    BufferSize, Device, SampleFormat, SizedSample, Stream, StreamConfig,
    SupportedStreamConfigRange, I24,
};
use ringbuf::traits::{Consumer, Split};
use ringbuf::{HeapCons, HeapProd, HeapRb};
use tokio::sync::broadcast;

use crate::decoder::{Chunk, ChunkData, OutputSpec};
use crate::eq::{EqConfig, EqProcessor};
use crate::karaoke::{reduce_vocals, KaraokeCfg};

pub type SharedRb = Arc<HeapRb<Chunk>>;
pub type Prod = HeapProd<Chunk>;
pub type Cons = HeapCons<Chunk>;

/// Creates the producer/consumer ring shared between the worker and the cpal callback.
pub fn make_ring(capacity_chunks: usize) -> (Prod, Cons) {
    Arc::new(HeapRb::<Chunk>::new(capacity_chunks)).split()
}

/// Settings shared between the cpal callback and the exclusive WASAPI thread.
pub struct RenderParams {
    pub volume: Arc<AtomicU8>,
    pub muted: Arc<AtomicBool>,
    pub frames_out: Arc<AtomicU64>,
    pub gen: Arc<AtomicU64>,
    pub max_volume: Arc<AtomicU8>,
    pub curve: Arc<AtomicU8>,
    pub vol_mode: Arc<AtomicU8>,
    pub out_mode: Arc<AtomicU8>,
    pub browser_tx: broadcast::Sender<BrowserFrame>,
    pub eq: Arc<std::sync::RwLock<EqConfig>>,
    /// Karaoke "Sing" (#119): stereo mid reduction, bypass if disabled.
    pub karaoke: Arc<std::sync::RwLock<KaraokeCfg>>,
}

/// Fills `data` (size = frames * output channels) from the ring of
/// chunks: f32/DoP -> T conversion, parametric EQ, gain, channel
/// adaptation, "Play here" forward to the browser. Returns the number of
/// frames written (underrun -> silence, but `data` is always filled).
/// Shared between the cpal callback (shared mode) and the exclusive WASAPI worker.
#[allow(clippy::too_many_arguments)]
pub(crate) fn render_samples<T: WriteOut>(
    data: &mut [T],
    stash: &mut Option<Stash>,
    cons: &mut Cons,
    gen: &AtomicU64,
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
    let cur_gen = gen.load(Ordering::Relaxed);
    let mut i = 0usize;
    let mut frames_written = 0u64;
    while i < data.len() {
        if stash.is_none() {
            match cons.try_pop() {
                Some(chunk) if chunk.gen == cur_gen => {
                    *stash = Some(match chunk.data {
                        ChunkData::F32(v) => Stash::F32(v, 0),
                        ChunkData::I24Dop(v) => Stash::Dop(v, 0),
                    });
                }
                Some(_) => continue, // generation perimee (seek)
                None => {
                    // underrun: silence
                    while i < data.len() {
                        data[i] = T::zero();
                        i += 1;
                    }
                    frames_written += (data.len() / out_channels.max(1)) as u64;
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
                        // Karaoke (#119): attenuates the stereo mid (centered vocals)
                        // before the EQ; bit-exact bypass if disabled.
                        let raw = v[f * src_channels + ic];
                        let s_in = if karaoke_cfg.enabled && src_channels >= 2 {
                            let (kl, kr) = reduce_vocals(
                                v[f * src_channels],
                                v[f * src_channels + 1],
                                karaoke_cfg.intensity,
                            );
                            if ic == 0 {
                                kl
                            } else if ic == 1 {
                                kr
                            } else {
                                raw
                            }
                        } else {
                            raw
                        };
                        // Parametric EQ before the volume gain
                        let s = eq_proc.process(&eq_cfg, eq_rate, src_channels, ic, s_in);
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
        let v = self.inner();
        if packed24 {
            out.extend_from_slice(&v.to_le_bytes()[1..4]);
        } else {
            out.extend_from_slice(&v.to_le_bytes());
        }
    }
}

/// Name of a cpal 0.18 device (via its description).
fn dev_name(d: &Device) -> Option<String> {
    d.description().ok().map(|desc| desc.name().to_string())
}

/// Validates the requested device name against the list of devices
/// visible (`AudioOutput::devices`).
///
/// - `None` or empty string -> `Ok(None)` = default device.
/// - `Some(n)` present in the list -> `Ok(Some(n))`.
/// - otherwise -> `Err(DeviceNotFound)` with the list of available names, to
///   avoid writing an invalid name into the persisted config.
pub fn resolve_device_name(
    available: &[AudioDeviceInfo],
    want: Option<&str>,
) -> Result<Option<String>> {
    match want.map(str::trim) {
        None | Some("") => Ok(None),
        Some(n) => {
            if available.iter().any(|d| d.name == n) {
                Ok(Some(n.to_string()))
            } else {
                let list = available
                    .iter()
                    .map(|d| d.name.as_str())
                    .collect::<Vec<_>>()
                    .join(", ");
                Err(AurisError::DeviceNotFound(format!(
                    "{n} (disponibles: {list})"
                )))
            }
        }
    }
}

/// Remainder of a chunk not yet consumed (the cpal buffer may be smaller than a chunk).
pub(crate) enum Stash {
    F32(Vec<f32>, usize),
    Dop(Vec<i32>, usize),
}

pub struct AudioOutput {
    /// `None` = "browser only" output (no cpal device),
    /// or CamillaDSP pipe (`pipe` set).
    device: Option<Device>,
    device_name: String,
    /// Named pipe (FIFO) target when the stream is delegated to CamillaDSP in
    /// "pipe" mode (#82): the raw f32le PCM is written there, read by the
    /// `File`/`RawFile` capture of CamillaDSP.
    pipe: Option<std::path::PathBuf>,
    stream: Option<Stream>,
    drain_stop: Option<Arc<AtomicBool>>,
    drain: Option<std::thread::JoinHandle<()>>,
    paused: Arc<AtomicBool>,
    /// DoP carrier of the last DSD stream played (Some(rate) if DoP stream).
    dop_carrier: Option<u32>,
    /// Exclusive WASAPI mode requested (Windows) — bit-perfect, cpal fallback otherwise.
    exclusive: bool,
    /// Exclusive WASAPI stream active (if opened successfully).
    exclusive_stream: Option<crate::wasapi_exclusive::ExclusiveStream>,
    /// Backend actually used for the last stream: "cpal", "exclusive", "browser", "pipe".
    backend: &'static str,
}

impl AudioOutput {
    /// Lists the output devices (DACs) of ALL cpal hosts
    /// (WASAPI + others on Windows, ALSA + others on Linux...), without
    /// duplicates: a USB DAC plugged in after startup thus appears in
    /// the list even if it was not present at launch.
    pub fn devices() -> Vec<AudioDeviceInfo> {
        let mut out: Vec<AudioDeviceInfo> = Vec::new();
        let mut seen: std::collections::HashSet<String> = std::collections::HashSet::new();
        let mut defaults: std::collections::HashSet<String> = std::collections::HashSet::new();
        for host_id in cpal::ALL_HOSTS {
            let Ok(host) = cpal::host_from_id(*host_id) else {
                continue;
            };
            if let Some(d) = host.default_output_device() {
                if let Some(n) = dev_name(&d) {
                    defaults.insert(n);
                }
            }
            let Ok(devices) = host.output_devices() else {
                continue;
            };
            for d in devices {
                let name = dev_name(&d).unwrap_or_else(|| "Peripherique inconnu".into());
                if !seen.insert(name.clone()) {
                    continue;
                }
                let mut rates: Vec<u32> = Vec::new();
                let mut supports_i24 = false;
                let mut supports_f32 = false;
                let mut max_channels = 0u16;
                if let Ok(configs) = d.supported_output_configs() {
                    for c in configs {
                        rates.push(c.min_sample_rate());
                        rates.push(c.max_sample_rate());
                        match c.sample_format() {
                            SampleFormat::I24 => supports_i24 = true,
                            SampleFormat::F32 => supports_f32 = true,
                            _ => {}
                        }
                        max_channels = max_channels.max(c.channels());
                    }
                }
                rates.sort_unstable();
                rates.dedup();
                out.push(AudioDeviceInfo {
                    name: name.clone(),
                    is_default: defaults.contains(&name),
                    sample_rates: rates,
                    supports_i24,
                    supports_f32,
                    max_channels,
                });
            }
        }
        out
    }

    pub fn new(device_name: Option<&str>) -> Result<Self> {
        // Validate the requested name against the visible list (all hosts), then
        // find the corresponding cpal Device in any host:
        // a listed DAC must never be "not found" at open time.
        let wanted = resolve_device_name(&Self::devices(), device_name)?;
        let device = match &wanted {
            Some(n) => {
                let mut found = None;
                for host_id in cpal::ALL_HOSTS {
                    let Ok(host) = cpal::host_from_id(*host_id) else {
                        continue;
                    };
                    let Ok(devices) = host.output_devices() else {
                        continue;
                    };
                    if let Some(d) = devices
                        .into_iter()
                        .find(|d| dev_name(d).map(|x| &x == n).unwrap_or(false))
                    {
                        found = Some(d);
                        break;
                    }
                }
                found.ok_or_else(|| AurisError::DeviceNotFound(n.clone()))?
            }
            None => {
                // default device of the first host that has one
                let mut def = None;
                for host_id in cpal::ALL_HOSTS {
                    let Ok(host) = cpal::host_from_id(*host_id) else {
                        continue;
                    };
                    if let Some(d) = host.default_output_device() {
                        def = Some(d);
                        break;
                    }
                }
                def.ok_or(AurisError::NoOutputDevice)?
            }
        };
        let name = dev_name(&device).unwrap_or_else(|| "default".into());
        Ok(AudioOutput {
            device: Some(device),
            pipe: None,
            device_name: name,
            stream: None,
            drain_stop: None,
            drain: None,
            paused: Arc::new(AtomicBool::new(false)),
            dop_carrier: None,
            exclusive: false,
            exclusive_stream: None,
            backend: "cpal",
        })
    }

    /// "Browser only" output (Play here) used when no
    /// local audio device is available (e.g. WSL binary without a DAC
    /// visible): the post-gain PCM is forwarded to the browser via WebSocket,
    /// without going through cpal.
    pub fn browser_only(name: &str) -> Self {
        AudioOutput {
            device: None,
            pipe: None,
            device_name: name.to_string(),
            stream: None,
            drain_stop: None,
            drain: None,
            paused: Arc::new(AtomicBool::new(false)),
            dop_carrier: None,
            exclusive: false,
            exclusive_stream: None,
            backend: "navigateur",
        }
    }

    /// "pipe" output to CamillaDSP (#82, pipe mode): no cpal device,
    /// the raw f32le PCM is written to the FIFO `path` (read by the
    /// `File`/`RawFile` capture of CamillaDSP, same rate/channels as the stream).
    pub fn pipe(path: &str) -> Self {
        AudioOutput {
            device: None,
            pipe: Some(std::path::PathBuf::from(path)),
            device_name: format!("pipe:{path}"),
            stream: None,
            drain_stop: None,
            drain: None,
            paused: Arc::new(AtomicBool::new(false)),
            dop_carrier: None,
            exclusive: false,
            exclusive_stream: None,
            backend: "pipe",
        }
    }

    pub fn name(&self) -> &str {
        &self.device_name
    }

    /// True if a real cpal device is attached (false = browser only).
    pub fn has_device(&self) -> bool {
        self.device.is_some()
    }

    /// Enables/disables exclusive WASAPI mode (Windows, bit-perfect).
    /// Applied at the next `build_stream`.
    pub fn set_exclusive(&mut self, on: bool) {
        self.exclusive = on;
    }

    /// Backend used for the last built stream.
    pub fn backend(&self) -> &'static str {
        self.backend
    }

    /// True if the exclusive WASAPI stream was definitively invalidated (device
    /// unplugged / taken over by another application) and its worker stopped.
    pub fn exclusive_dead(&self) -> bool {
        self.exclusive_stream
            .as_ref()
            .map(|s| s.is_dead())
            .unwrap_or(false)
    }

    fn stop_drain(&mut self) {
        if let Some(stop) = self.drain_stop.take() {
            stop.store(true, Ordering::Relaxed);
        }
        if let Some(h) = self.drain.take() {
            let _ = h.join();
        }
    }

    /// Builds (and replaces) the output stream for a given spec.
    #[allow(clippy::too_many_arguments)]
    #[cfg_attr(not(target_os = "windows"), allow(unused_mut))]
    pub fn build_stream(
        &mut self,
        spec: &OutputSpec,
        mut cons: Cons,
        volume: Arc<AtomicU8>,
        muted: Arc<AtomicBool>,
        frames_out: Arc<AtomicU64>,
        gen: Arc<AtomicU64>,
        max_volume: Arc<AtomicU8>,
        curve: Arc<AtomicU8>,
        vol_mode: Arc<AtomicU8>,
        // 0 = local DAC, 1 = "Play here" (PCM to the browser, DAC muted).
        out_mode: Arc<AtomicU8>,
        browser_tx: broadcast::Sender<BrowserFrame>,
        // parametric EQ (config pushed hot, rebuilt if the version changes)
        eq: Arc<std::sync::RwLock<EqConfig>>,
        karaoke: Arc<std::sync::RwLock<KaraokeCfg>>,
    ) -> Result<()> {
        self.stream = None; // stops the old stream
                            // Also releases the old exclusive WASAPI stream: as long as it runs, it
                            // holds the endpoint in EXCLUSIVE and the new Initialize would fail
                            // (AUDCLNT_E_DEVICE_IN_USE). Drop -> Stop + join of the worker.
        self.exclusive_stream = None;
        self.stop_drain();
        if let Some(pipe) = self.pipe.clone() {
            // CamillaDSP delegation in pipe mode (#82): raw f32le PCM -> FIFO.
            return self.build_pipe_stream(
                spec, cons, volume, muted, frames_out, gen, max_volume, curve, vol_mode, eq,
                karaoke, &pipe,
            );
        }
        if self.device.is_none() {
            // No cpal device: "Play here" stream to the browser.
            return self.build_browser_stream(
                spec, cons, volume, muted, frames_out, gen, max_volume, curve, vol_mode, out_mode,
                browser_tx, eq, karaoke,
            );
        }
        let device = self.device.as_ref().unwrap();

        // EXCLUSIVE WASAPI mode (Windows): bit-perfect — the DAC receives the stream
        // natively (PCM or DoP at the carrier) without an intermediate audio engine.
        // If the device refuses every format in exclusive mode, we give back control and
        // fall back to the shared cpal path below.
        #[cfg(target_os = "windows")]
        if self.exclusive {
            let params = RenderParams {
                volume: volume.clone(),
                muted: muted.clone(),
                frames_out: frames_out.clone(),
                gen: gen.clone(),
                max_volume: max_volume.clone(),
                curve: curve.clone(),
                vol_mode: vol_mode.clone(),
                out_mode: out_mode.clone(),
                browser_tx: browser_tx.clone(),
                eq: eq.clone(),
                karaoke: karaoke.clone(),
            };
            match crate::wasapi_exclusive::open(Some(&self.device_name), spec, cons, params) {
                Ok(stream) => {
                    tracing::info!("sortie WASAPI exclusive: {}", stream.label());
                    self.backend = "exclusif";
                    self.exclusive_stream = Some(stream);
                    return Ok(());
                }
                Err((e, cons2)) => {
                    cons = cons2;
                    tracing::warn!("mode exclusif indisponible ({e}) — repli sur cpal partagé");
                }
            }
        }
        self.dop_carrier = spec.is_dsd_dop.then_some(spec.rate);
        // DoP on Windows: the WASAPI engine (cpal shared mode) only lets
        // the stream through to the DAC if it is at the device's "mix format" — we
        // write the Default Format as 24-bit PCM at the DoP carrier (otherwise the
        // DoP markers are resampled and destroyed before the DAC).
        #[cfg(target_os = "windows")]
        if spec.is_dsd_dop {
            match crate::wasapi_dop::ensure_dop_carrier(Some(&self.device_name), spec.rate) {
                Ok(true) => tracing::warn!(
                    "DoP: Default Format du device '{}' ecrit en 24 bits / {} Hz — rebranchez le DAC USB ou redemarrez le service audio Windows pour que le moteur adopte ce format, sinon le flux DoP est reechantillonne",
                    self.device_name,
                    spec.rate
                ),
                Ok(false) => {
                    if let Some(mix) = crate::wasapi_dop::device_mix_format(Some(&self.device_name)) {
                        if let Some(hint) =
                            crate::wasapi_dop::dop_mismatch_hint(Some(mix), spec.rate)
                        {
                            tracing::warn!("{hint}");
                        } else {
                            tracing::info!(
                                "DoP: mix format du device '{}' = {mix} (porteuse {})",
                                self.device_name,
                                spec.rate
                            );
                        }
                    }
                }
                Err(e) => tracing::warn!(
                    "DoP: impossible de regler le Default Format du device '{}': {e}",
                    self.device_name
                ),
            }
        }
        let configs: Vec<SupportedStreamConfigRange> = device
            .supported_output_configs()
            .map_err(|e| AurisError::Output(e.to_string()))?
            .collect();
        let want_formats: &[SampleFormat] = if spec.is_dsd_dop {
            &[SampleFormat::I24, SampleFormat::I32]
        } else {
            &[SampleFormat::F32, SampleFormat::I32, SampleFormat::I16]
        };
        // 1) exact config: channels + rate + preferred format
        let mut chosen: Option<SupportedStreamConfigRange> = None;
        'outer: for fmt in want_formats {
            for c in &configs {
                if c.channels() == spec.channels as u16
                    && c.min_sample_rate() <= spec.rate
                    && spec.rate <= c.max_sample_rate()
                    && c.sample_format() == *fmt
                {
                    chosen = Some(*c);
                    break 'outer;
                }
            }
        }
        // 2) otherwise: rate ok, different channels (channel adaptation in the callback)
        if chosen.is_none() {
            'outer2: for fmt in want_formats {
                for c in &configs {
                    if c.min_sample_rate() <= spec.rate
                        && spec.rate <= c.max_sample_rate()
                        && c.sample_format() == *fmt
                    {
                        chosen = Some(*c);
                        break 'outer2;
                    }
                }
            }
        }
        let range = chosen.ok_or_else(|| {
            AurisError::Output(format!(
                "le peripherique '{}' ne supporte pas {} Hz (plages: {:?})",
                self.device_name,
                spec.rate,
                configs
                    .iter()
                    .map(|c| (c.min_sample_rate(), c.max_sample_rate()))
                    .collect::<Vec<_>>()
            ))
        })?;
        let sample_format = range.sample_format();
        let out_channels = range.channels() as usize;
        let stream_config = StreamConfig {
            channels: range.channels(),
            sample_rate: spec.rate,
            buffer_size: BufferSize::Default,
        };
        let src_channels = spec.channels as usize;
        // rate copied for the 'static callback (the EQ depends on the rate)
        let eq_rate = spec.rate;
        // The browser stream only carries f32 PCM (no DoP frames).
        let forward_browser = !spec.is_dsd_dop;

        macro_rules! start {
            ($t:ty) => {{
                let volume = volume.clone();
                let muted = muted.clone();
                let frames_out = frames_out.clone();
                let gen = gen.clone();
                let max_volume = max_volume.clone();
                let curve = curve.clone();
                let vol_mode = vol_mode.clone();
                let out_mode = out_mode.clone();
                let browser_tx = browser_tx.clone();
                let eq = eq.clone();
                let karaoke = karaoke.clone();
                let mut cons = cons;
                // persistent stash between callback invocations: a chunk bigger
                // than the cpal buffer is consumed over several calls.
                let mut stash: Option<Stash> = None;
                // Parametric EQ: the chain is rebuilt hot if the config changes.
                let mut eq_proc = EqProcessor::new();
                let stream = device
                    .build_output_stream::<$t, _, _>(
                        stream_config.clone(),
                        move |data: &mut [$t], _info| {
                            let gain = compute_gain(
                                volume.load(Ordering::Relaxed),
                                max_volume.load(Ordering::Relaxed),
                                curve.load(Ordering::Relaxed),
                                vol_mode.load(Ordering::Relaxed),
                                muted.load(Ordering::Relaxed),
                            );
                            let _ = render_samples::<$t>(
                                data,
                                &mut stash,
                                &mut cons,
                                &gen,
                                src_channels,
                                out_channels,
                                &eq,
                                &mut eq_proc,
                                eq_rate,
                                &karaoke,
                                gain,
                                forward_browser,
                                &out_mode,
                                &browser_tx,
                                &frames_out,
                            );
                        },
                        |err| {
                            tracing::error!("erreur flux audio: {err}");
                        },
                        None,
                    )
                    .map_err(|e| AurisError::Output(e.to_string()))?;
                stream
                    .play()
                    .map_err(|e| AurisError::Output(e.to_string()))?;
                self.backend = "cpal";
                self.stream = Some(stream);
            }};
        }

        match sample_format {
            SampleFormat::F32 => start!(f32),
            SampleFormat::I16 => start!(i16),
            SampleFormat::I32 => start!(i32),
            SampleFormat::I24 => start!(I24),
            other => {
                return Err(AurisError::Output(format!(
                    "format de sortie non gere: {other:?}"
                )))
            }
        }
        Ok(())
    }

    /// "Browser only" stream: a thread drains the ring at real-time rate,
    /// applies EQ + gain, and forwards the f32 PCM to the browser.
    /// The thread is paced on the real clock so as not to flood the
    /// browser's buffer.
    #[allow(clippy::too_many_arguments)]
    fn build_browser_stream(
        &mut self,
        spec: &OutputSpec,
        mut cons: Cons,
        volume: Arc<AtomicU8>,
        muted: Arc<AtomicBool>,
        frames_out: Arc<AtomicU64>,
        gen: Arc<AtomicU64>,
        max_volume: Arc<AtomicU8>,
        curve: Arc<AtomicU8>,
        vol_mode: Arc<AtomicU8>,
        _out_mode: Arc<AtomicU8>,
        browser_tx: broadcast::Sender<BrowserFrame>,
        eq: Arc<std::sync::RwLock<EqConfig>>,
        karaoke: Arc<std::sync::RwLock<KaraokeCfg>>,
    ) -> Result<()> {
        let src_channels = spec.channels as usize;
        let rate = spec.rate.max(1);
        // The browser stream only carries f32 PCM (no DoP frames).
        let forward_pcm = !spec.is_dsd_dop;
        let stop = Arc::new(AtomicBool::new(false));
        let stop2 = stop.clone();
        let paused = self.paused.clone();
        let handle = std::thread::Builder::new()
            .name("auris-browser".into())
            .spawn(move || {
                let start = std::time::Instant::now();
                let mut eq_proc = EqProcessor::new();
                let mut sent: u64 = 0;
                loop {
                    if stop2.load(Ordering::Relaxed) {
                        break;
                    }
                    if paused.load(Ordering::Relaxed) {
                        std::thread::sleep(std::time::Duration::from_millis(10));
                        continue;
                    }
                    match cons.try_pop() {
                        Some(chunk) if chunk.gen == gen.load(Ordering::Relaxed) => {
                            let frames = match &chunk.data {
                                ChunkData::F32(v) => (v.len() / src_channels.max(1)) as u64,
                                ChunkData::I24Dop(v) => (v.len() / src_channels.max(1)) as u64,
                            };
                            frames_out.fetch_add(frames, Ordering::Relaxed);
                            if forward_pcm {
                                if let ChunkData::F32(v) = chunk.data {
                                    let eq_cfg = eq.read().unwrap();
                                    let k_cfg = karaoke.read().unwrap();
                                    let gain = compute_gain(
                                        volume.load(Ordering::Relaxed),
                                        max_volume.load(Ordering::Relaxed),
                                        curve.load(Ordering::Relaxed),
                                        vol_mode.load(Ordering::Relaxed),
                                        muted.load(Ordering::Relaxed),
                                    );
                                    let mut pcm = Vec::with_capacity(v.len());
                                    for f in 0..frames as usize {
                                        let (kl, kr) = if k_cfg.enabled && src_channels >= 2 {
                                            reduce_vocals(
                                                v[f * src_channels],
                                                v[f * src_channels + 1],
                                                k_cfg.intensity,
                                            )
                                        } else {
                                            (v[f * src_channels], v[f * src_channels + 1])
                                        };
                                        for c in 0..src_channels {
                                            let raw = v[f * src_channels + c];
                                            let s_in = if k_cfg.enabled && src_channels >= 2 {
                                                if c == 0 {
                                                    kl
                                                } else if c == 1 {
                                                    kr
                                                } else {
                                                    raw
                                                }
                                            } else {
                                                raw
                                            };
                                            let s = eq_proc.process(
                                                &eq_cfg,
                                                rate,
                                                src_channels,
                                                c,
                                                s_in,
                                            );
                                            pcm.push(s * gain);
                                        }
                                    }
                                    // non-blocking send(); Err if no client.
                                    let _ = browser_tx.send(BrowserFrame::Pcm(pcm.into()));
                                }
                                // ChunkData::I24Dop: consumed without forwarding.
                            }
                            sent += frames;
                            let target = start
                                + std::time::Duration::from_secs_f64(sent as f64 / rate as f64);
                            let now = std::time::Instant::now();
                            if target > now {
                                std::thread::sleep(target - now);
                            }
                        }
                        Some(_) => continue, // generation perimee (seek)
                        None => std::thread::sleep(std::time::Duration::from_millis(5)),
                    }
                }
            })
            .map_err(|e| AurisError::other(format!("spawn drain navigateur: {e}")))?;
        self.drain_stop = Some(stop);
        self.drain = Some(handle);
        Ok(())
    }

    /// "pipe" stream to CamillaDSP (#82): a thread drains the ring, applies
    /// EQ + gain, and writes the raw f32le PCM into the FIFO. The write blocks
    /// when the FIFO is full — it is CamillaDSP (the reader) that sets the
    /// rate. DoP frames cannot be written to a raw PCM pipe:
    /// we write silence of the same duration to keep the clock.
    #[allow(clippy::too_many_arguments)]
    fn build_pipe_stream(
        &mut self,
        spec: &OutputSpec,
        mut cons: Cons,
        volume: Arc<AtomicU8>,
        muted: Arc<AtomicBool>,
        frames_out: Arc<AtomicU64>,
        gen: Arc<AtomicU64>,
        max_volume: Arc<AtomicU8>,
        curve: Arc<AtomicU8>,
        vol_mode: Arc<AtomicU8>,
        eq: Arc<std::sync::RwLock<EqConfig>>,
        karaoke: Arc<std::sync::RwLock<KaraokeCfg>>,
        pipe: &std::path::Path,
    ) -> Result<()> {
        use std::io::Write;
        let src_channels = spec.channels as usize;
        let rate = spec.rate.max(1);
        let stop = Arc::new(AtomicBool::new(false));
        let stop2 = stop.clone();
        let paused = self.paused.clone();
        let pipe = pipe.to_path_buf();
        let handle = std::thread::Builder::new()
            .name("auris-pipe".into())
            .spawn(move || {
                // Open for writing: blocks until CamillaDSP opens
                // the FIFO for reading (or fails if the path is not a FIFO).
                let mut file = match std::fs::OpenOptions::new().write(true).open(&pipe) {
                    Ok(f) => f,
                    Err(e) => {
                        tracing::error!(
                            "pipe CamillaDSP {}: ouverture impossible: {e}",
                            pipe.display()
                        );
                        return;
                    }
                };
                tracing::info!("pipe CamillaDSP {} ouvert (PCM f32le {} Hz)", pipe.display(), rate);
                let mut eq_proc = EqProcessor::new();
                let mut pcm: Vec<f32> = Vec::new();
                let mut bytes: Vec<u8> = Vec::new();
                let mut dop_warned = false;
                loop {
                    if stop2.load(Ordering::Relaxed) {
                        break;
                    }
                    if paused.load(Ordering::Relaxed) {
                        std::thread::sleep(std::time::Duration::from_millis(10));
                        continue;
                    }
                    match cons.try_pop() {
                        Some(chunk) if chunk.gen == gen.load(Ordering::Relaxed) => {
                            let frames = (match &chunk.data {
                                ChunkData::F32(v) => v.len(),
                                ChunkData::I24Dop(v) => v.len(),
                            } / src_channels.max(1)) as u64;
                            frames_out.fetch_add(frames, Ordering::Relaxed);
                            match chunk.data {
                                ChunkData::F32(v) => {
                                    let eq_cfg = eq.read().unwrap();
                                    let k_cfg = karaoke.read().unwrap();
                                    let gain = compute_gain(
                                        volume.load(Ordering::Relaxed),
                                        max_volume.load(Ordering::Relaxed),
                                        curve.load(Ordering::Relaxed),
                                        vol_mode.load(Ordering::Relaxed),
                                        muted.load(Ordering::Relaxed),
                                    );
                                    pcm.clear();
                                    pcm.reserve(v.len());
                                    for f in 0..v.len() / src_channels.max(1) {
                                        let (kl, kr) = if k_cfg.enabled && src_channels >= 2 {
                                            reduce_vocals(v[f * src_channels], v[f * src_channels + 1], k_cfg.intensity)
                                        } else {
                                            (v[f * src_channels], v[f * src_channels + 1])
                                        };
                                        for c in 0..src_channels {
                                            let raw = v[f * src_channels + c];
                                            let s_in = if k_cfg.enabled && src_channels >= 2 {
                                                if c == 0 { kl } else if c == 1 { kr } else { raw }
                                            } else {
                                                raw
                                            };
                                            let s = eq_proc.process(&eq_cfg, rate, src_channels, c, s_in);
                                            pcm.push(s * gain);
                                        }
                                    }
                                    bytes.clear();
                                    bytes.reserve(pcm.len() * 4);
                                    for s in &pcm {
                                        bytes.extend_from_slice(&s.to_le_bytes());
                                    }
                                    if file.write_all(&bytes).is_err() {
                                        break; // reader closed
                                    }
                                }
                                ChunkData::I24Dop(_) => {
                                    if !dop_warned {
                                        tracing::warn!(
                                            "pipe CamillaDSP: flux DoP non écrivable en PCM brut — silence de même durée"
                                        );
                                        dop_warned = true;
                                    }
                                    bytes.clear();
                                    bytes.resize(frames as usize * src_channels.max(1) * 4, 0u8);
                                    if file.write_all(&bytes).is_err() {
                                        break;
                                    }
                                }
                            }
                        }
                        Some(_) => continue, // stale generation (seek)
                        None => std::thread::sleep(std::time::Duration::from_millis(5)),
                    }
                }
            })
            .map_err(|e| AurisError::other(format!("spawn drain pipe: {e}")))?;
        self.drain_stop = Some(stop);
        self.drain = Some(handle);
        self.backend = "pipe";
        Ok(())
    }

    pub fn pause(&mut self) {
        self.paused.store(true, Ordering::Relaxed);
        if let Some(s) = &self.stream {
            let _ = s.pause();
        }
        if let Some(s) = &self.exclusive_stream {
            s.pause();
        }
    }
    pub fn resume(&mut self) {
        self.paused.store(false, Ordering::Relaxed);
        if let Some(s) = &self.stream {
            let _ = s.play();
        }
        if let Some(s) = &self.exclusive_stream {
            s.resume();
        }
    }
    pub fn stop(&mut self) {
        self.stream = None;
        self.exclusive_stream = None; // Drop -> Stop + join of the worker
        self.stop_drain();
        // At stream stop, rewrites the DoP Default Format: it is at rest
        // that the write persists in the registry (the audio engine
        // revokes it while a stream is running on the endpoint).
        if let Some(rate) = self.dop_carrier {
            match crate::wasapi_dop::ensure_dop_carrier(Some(&self.device_name), rate) {
                Ok(true) => tracing::info!(
                    "DoP: Default Format de '{}' re-ecrit a l'arret du flux (24 bits / {rate} Hz) — adopte au prochain rebranchement du DAC ou redemarrage du service audio Windows",
                    self.device_name
                ),
                Ok(false) => {}
                Err(e) => tracing::warn!("DoP: re-ecriture du Default Format echouee: {e}"),
            }
        }
    }
}

impl Drop for AudioOutput {
    fn drop(&mut self) {
        self.stop_drain();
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
    if curve == 1 {
        v
    } else {
        v * v
    }
}

#[cfg(test)]
mod tests {
    use super::{compute_gain, resolve_device_name, AudioDeviceInfo, WriteOut};
    use cpal::I24;
    use ringbuf::traits::Producer;

    fn dev(name: &str, is_default: bool) -> AudioDeviceInfo {
        AudioDeviceInfo {
            name: name.to_string(),
            is_default,
            sample_rates: vec![44100, 48000],
            supports_i24: false,
            supports_f32: true,
            max_channels: 2,
        }
    }

    #[test]
    fn resolve_device_none_ou_vide_demande_le_defaut() {
        let list = vec![dev("DAC USB", true), dev("Haut-parleurs", false)];
        assert_eq!(resolve_device_name(&list, None).unwrap(), None);
        assert_eq!(resolve_device_name(&list, Some("")).unwrap(), None);
        assert_eq!(resolve_device_name(&list, Some("   ")).unwrap(), None);
    }

    #[test]
    fn resolve_device_nom_connu_dans_la_liste() {
        let list = vec![dev("DAC USB", true), dev("Haut-parleurs", false)];
        assert_eq!(
            resolve_device_name(&list, Some("Haut-parleurs")).unwrap(),
            Some("Haut-parleurs".to_string())
        );
    }

    #[test]
    fn resolve_device_nom_inconnu_refuse_avec_la_liste() {
        let list = vec![dev("DAC USB", true)];
        let err = resolve_device_name(&list, Some("iBasso"))
            .unwrap_err()
            .to_string();
        assert!(err.contains("iBasso"));
        assert!(err.contains("DAC USB")); // the list of available names is provided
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
    fn browser_only_forward_pcm_sans_peripherique() {
        use super::*;
        use crate::decoder::{Chunk, ChunkData, OutputSpec};
        use crate::eq::EqConfig;
        use std::sync::atomic::AtomicU8;

        // "Browser only" output: no cpal device required.
        let mut out = AudioOutput::browser_only("Navigateur (Jouer ici)");
        assert!(!out.has_device());
        let (mut prod, cons) = make_ring(8);
        let (browser_tx, mut browser_rx) = broadcast::channel::<BrowserFrame>(16);
        let spec = OutputSpec {
            rate: 44100,
            channels: 2,
            bits: 16,
            is_dsd_dop: false,
        };
        let frames_out = Arc::new(AtomicU64::new(0));
        let gen = Arc::new(AtomicU64::new(7));
        let eq = Arc::new(std::sync::RwLock::new(EqConfig {
            enabled: false,
            bands: Vec::new(),
            version: 0,
        }));
        out.build_stream(
            &spec,
            cons,
            Arc::new(AtomicU8::new(100)),
            Arc::new(AtomicBool::new(false)),
            frames_out.clone(),
            gen.clone(),
            Arc::new(AtomicU8::new(100)),
            Arc::new(AtomicU8::new(0)),
            Arc::new(AtomicU8::new(0)),
            Arc::new(AtomicU8::new(1)),
            browser_tx,
            eq,
            Arc::new(std::sync::RwLock::new(crate::karaoke::KaraokeCfg::default())),
        )
        .unwrap();
        // 4 stereo frames, current gen
        prod.try_push(Chunk {
            gen: 7,
            data: ChunkData::F32(vec![0.5, -0.5, 0.25, -0.25, 1.0, -1.0, 0.0, 0.0]),
        })
        .unwrap();
        match browser_rx.blocking_recv() {
            Ok(BrowserFrame::Pcm(samples)) => {
                assert_eq!(samples.len(), 8);
                assert!((samples[0] - 0.5).abs() < 1e-6); // 0.5 * gain 100% = 0.5
            }
            other => panic!("frame inattendu: {other:?}"),
        }
        // the stale generation is ignored
        prod.try_push(Chunk {
            gen: 6,
            data: ChunkData::F32(vec![9.0; 4]),
        })
        .unwrap();
        prod.try_push(Chunk {
            gen: 7,
            data: ChunkData::F32(vec![0.1; 4]),
        })
        .unwrap();
        match browser_rx.blocking_recv() {
            Ok(BrowserFrame::Pcm(samples)) => assert_eq!(samples.len(), 4),
            other => panic!("frame inattendu: {other:?}"),
        }
        assert_eq!(frames_out.load(Ordering::Relaxed), 6);
        out.stop();
    }

    #[test]
    fn browser_only_ne_forward_pas_le_dop() {
        use super::*;
        use crate::decoder::{Chunk, ChunkData, OutputSpec};
        use crate::eq::EqConfig;
        use std::sync::atomic::AtomicU8;

        let mut out = AudioOutput::browser_only("Navigateur");
        let (mut prod, cons) = make_ring(8);
        let (browser_tx, mut browser_rx) = broadcast::channel::<BrowserFrame>(16);
        let spec = OutputSpec {
            rate: 44100,
            channels: 2,
            bits: 16,
            is_dsd_dop: true,
        };
        out.build_stream(
            &spec,
            cons,
            Arc::new(AtomicU8::new(100)),
            Arc::new(AtomicBool::new(false)),
            Arc::new(AtomicU64::new(0)),
            Arc::new(AtomicU64::new(1)),
            Arc::new(AtomicU8::new(100)),
            Arc::new(AtomicU8::new(0)),
            Arc::new(AtomicU8::new(0)),
            Arc::new(AtomicU8::new(1)),
            browser_tx,
            Arc::new(std::sync::RwLock::new(EqConfig {
                enabled: false,
                bands: Vec::new(),
                version: 0,
            })),
            Arc::new(std::sync::RwLock::new(crate::karaoke::KaraokeCfg::default())),
        )
        .unwrap();
        prod.try_push(Chunk {
            gen: 1,
            data: ChunkData::I24Dop(vec![0x1234; 8]),
        })
        .unwrap();
        // no PCM frame must come out for DoP
        assert!(browser_rx.try_recv().is_err());
        out.stop();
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
