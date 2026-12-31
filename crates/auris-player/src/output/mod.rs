//! Cross-platform audio output via cpal:
//! ALSA (Raspberry Pi / Linux), CoreAudio (macOS), WASAPI (Windows).
//!
//! - PCM: we push f32 (cpal converts to the DAC's format).
//! - DSD: we push 24-bit DoP frames to an I24 (or shifted I32) stream,
//!   which delivers native DSD (up to DSD256) to DoP-compatible DACs.
//! - No resampling: the stream rate = the rate required by the track.

mod alsa_dsd;
mod cpal_stream;
mod declick;
mod live;
mod render;
mod virtual_stream;

use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use auris_core::{AudioDeviceInfo, AurisError, Result, looks_like_bluetooth};
use cpal::traits::{DeviceTrait, HostTrait, StreamTrait};
use cpal::{Device, SampleFormat, Stream};
use ringbuf::traits::Split;
use ringbuf::{HeapCons, HeapProd, HeapRb};

use crate::decoder::Chunk;

pub use render::compute_gain;
pub(crate) use render::{RenderParams, RenderState, render_samples};
// used by the exclusive WASAPI worker (Windows) and period-buffer tests
#[cfg(any(target_os = "windows", test))]
pub(crate) use render::WriteOut;

/// Listing the devices opens each card for a moment: a track starting right then
/// would find its DAC busy and fall back to the default output (#820).
pub(crate) static DEVICE_ACCESS: Mutex<()> = Mutex::new(());

/// A dead or very slow device must not block the engine.
const MAX_FADE_WAIT: Duration = Duration::from_millis(500);

pub type SharedRb = Arc<HeapRb<Chunk>>;
pub type Prod = HeapProd<Chunk>;
pub type Cons = HeapCons<Chunk>;

/// Creates the producer/consumer ring shared between the worker and the cpal callback.
pub fn make_ring(capacity_chunks: usize) -> (Prod, Cons) {
    Arc::new(HeapRb::<Chunk>::new(capacity_chunks)).split()
}

/// Name of a cpal 0.18 device (via its description).
fn dev_name(d: &Device) -> Option<String> {
    d.description().ok().map(|desc| desc.name().to_string())
}

/// ALSA lists `usbstream:CARD=…` for every USB card, but only the rare
/// `snd-usb-us122l` ones open this way: elsewhere it doubles the DAC with an
/// entry that never plays (#823).
fn is_usbstream(pcm_id: Option<&str>) -> bool {
    pcm_id.is_some_and(|id| id.starts_with("usbstream:"))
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
    /// Set while the stream stays open for the next track (#815).
    live: Option<live::LiveStream>,
    /// Time before a sample given to the cpal stream is heard (µs).
    latency_us: Arc<AtomicU64>,
    /// DoP carrier of the last DSD stream played (Some(rate) if DoP stream).
    dop_carrier: Option<u32>,
    /// Exclusive WASAPI mode requested (Windows) — bit-perfect, cpal fallback otherwise.
    exclusive: bool,
    /// Exclusive WASAPI stream active (if opened successfully).
    exclusive_stream: Option<crate::wasapi_exclusive::ExclusiveStream>,
    /// Deepest track the open stream plays without losing bits (#1094). `None`:
    /// it does not follow the depth of the tracks (all but the exclusive one).
    pub(crate) depth: Option<u8>,
    /// `dsd_mode = native` (#756): DoP streams go out as raw DSD on ALSA `hw:`.
    dsd_native: bool,
    native_dsd: Option<alsa_dsd::NativeDsdStream>,
    /// Fallback reason of the last `build_stream`, for the user.
    notice: Option<String>,
    /// Backend actually used for the last stream: "cpal", "exclusive", "browser", "pipe".
    backend: &'static str,
}

impl AudioOutput {
    /// Lists the output devices (DACs) of ALL cpal hosts
    /// (WASAPI + others on Windows, ALSA + others on Linux...), without
    /// duplicates: a USB DAC plugged in after startup thus appears in
    /// the list even if it was not present at launch.
    pub fn devices() -> Vec<AudioDeviceInfo> {
        let _access = crate::lock::lock(&DEVICE_ACCESS);
        let mut out: Vec<AudioDeviceInfo> = Vec::new();
        let mut seen: std::collections::HashSet<String> = std::collections::HashSet::new();
        let mut defaults: std::collections::HashSet<String> = std::collections::HashSet::new();
        for host_id in cpal::ALL_HOSTS {
            let Ok(host) = cpal::host_from_id(*host_id) else {
                continue;
            };
            if let Some(d) = host.default_output_device()
                && let Some(n) = dev_name(&d)
            {
                defaults.insert(n);
            }
            let Ok(devices) = host.output_devices() else {
                continue;
            };
            for d in devices {
                if is_usbstream(d.description().ok().as_ref().and_then(|d| d.driver())) {
                    continue;
                }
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
                    is_bluetooth: looks_like_bluetooth(&name),
                });
            }
        }
        out
    }

    /// The output device of this name, in any host.
    fn find(name: &str) -> Option<Device> {
        cpal::ALL_HOSTS
            .iter()
            .filter_map(|id| cpal::host_from_id(*id).ok()?.output_devices().ok())
            .flatten()
            .find(|d| dev_name(d).as_deref() == Some(name))
    }

    /// True when this device is listed now. Cheaper than `devices()`, which
    /// opens every device to read its formats.
    pub(crate) fn is_listed(name: &str) -> bool {
        Self::find(name).is_some()
    }

    pub fn new(device_name: Option<&str>) -> Result<Self> {
        // Validate the requested name against the visible list (all hosts), then
        // find the corresponding cpal Device in any host:
        // a listed DAC must never be "not found" at open time.
        let wanted = resolve_device_name(&Self::devices(), device_name)?;
        let device = match &wanted {
            Some(n) => Self::find(n).ok_or_else(|| AurisError::DeviceNotFound(n.clone()))?,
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
            live: None,
            latency_us: Arc::default(),
            dop_carrier: None,
            exclusive: false,
            exclusive_stream: None,
            depth: None,
            dsd_native: false,
            native_dsd: None,
            notice: None,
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
            live: None,
            latency_us: Arc::default(),
            dop_carrier: None,
            exclusive: false,
            exclusive_stream: None,
            depth: None,
            dsd_native: false,
            native_dsd: None,
            notice: None,
            backend: "navigateur",
        }
    }

    /// "pipe" output to CamillaDSP (#82, pipe mode): no cpal device,
    /// the raw f32le PCM is written to the FIFO `path` (read by the
    /// `File`/`RawFile` capture of CamillaDSP, same rate/channels as the stream).
    pub fn pipe(path: &str) -> Self {
        let mut out = Self::browser_only(&format!("pipe:{path}"));
        out.pipe = Some(std::path::PathBuf::from(path));
        out.backend = "pipe";
        out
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

    /// Native DSD output (`dsd_mode = native`), applied at the next `build_stream`.
    pub fn set_dsd_native(&mut self, on: bool) {
        self.dsd_native = on;
    }

    /// Why the last `build_stream` fell back (native DSD refused), once.
    pub fn take_notice(&mut self) -> Option<String> {
        self.notice.take()
    }

    /// Backend used for the last built stream.
    pub fn backend(&self) -> &'static str {
        self.backend
    }

    /// Whether a track of this depth keeps all its bits in the open stream.
    pub(crate) fn keeps_depth(&self, bits: u8) -> bool {
        self.depth.is_none_or(|depth| bits <= depth)
    }

    /// True if the exclusive WASAPI stream was definitively invalidated (device
    /// unplugged / taken over by another application) and its worker stopped.
    pub fn exclusive_dead(&self) -> bool {
        self.exclusive_stream
            .as_ref()
            .map(|s| s.is_dead())
            .unwrap_or(false)
    }

    pub(super) fn stop_drain(&mut self) {
        if let Some(stop) = self.drain_stop.take() {
            stop.store(true, Ordering::Relaxed);
        }
        if let Some(h) = self.drain.take() {
            let _ = h.join();
        }
    }

    /// Leaves the cpal stream the time to play its fade-out, already asked for
    /// by a new generation or a pause: closing it earlier cuts the sound (#815).
    fn wait_fade_out(&self) {
        if self.stream.is_some() {
            let buffered = Duration::from_micros(self.latency_us.load(Ordering::Relaxed));
            let fade = Duration::from_secs_f32(declick::FADE_SECS);
            std::thread::sleep((buffered + fade).min(MAX_FADE_WAIT));
        }
    }

    pub fn pause(&mut self) {
        let was_paused = self.paused.swap(true, Ordering::Relaxed);
        if self.live.is_some() {
            return; // the stream goes on with silence
        }
        if !was_paused {
            self.wait_fade_out();
        }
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

    /// True when the stream holds the DAC even with nothing to play.
    pub(crate) fn is_kept_open(&self) -> bool {
        self.live.is_some()
    }

    /// Stops and releases the DAC, for another program to use it.
    pub(crate) fn close(&mut self) {
        self.live = None;
        self.stop();
    }

    /// The caller bumps the generation first, so that the sound fades out.
    pub fn stop(&mut self) {
        if self.live.is_some() {
            return; // the stream goes on with silence
        }
        if !self.paused.load(Ordering::Relaxed) {
            self.wait_fade_out();
        }
        self.stream = None;
        self.exclusive_stream = None; // Drop -> Stop + join of the worker
        self.depth = None;
        self.native_dsd = None;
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

#[cfg(test)]
mod tests {
    use super::{AudioDeviceInfo, AudioOutput, DEVICE_ACCESS, resolve_device_name};

    fn dev(name: &str, is_default: bool) -> AudioDeviceInfo {
        AudioDeviceInfo {
            name: name.to_string(),
            is_default,
            sample_rates: vec![44100, 48000],
            supports_i24: false,
            supports_f32: true,
            max_channels: 2,
            is_bluetooth: auris_core::looks_like_bluetooth(name),
        }
    }

    #[test]
    fn listing_the_devices_waits_for_a_stream_being_opened_820() {
        let opening = crate::lock::lock(&DEVICE_ACCESS);
        let (tx, rx) = std::sync::mpsc::channel();
        std::thread::spawn(move || {
            AudioOutput::devices();
            let _ = tx.send(());
        });
        let wait = std::time::Duration::from_secs(3);
        assert!(rx.recv_timeout(wait).is_err(), "the cards were opened");
        drop(opening);
        assert!(rx.recv_timeout(wait * 10).is_ok(), "listed once it is open");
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
    fn a_usb_dac_is_not_listed_twice_823() {
        use super::is_usbstream;
        assert!(is_usbstream(Some("usbstream:CARD=DAC")));
        for usable in ["hw:CARD=DAC,DEV=0", "front:CARD=DAC,DEV=0", "default"] {
            assert!(!is_usbstream(Some(usable)), "{usable}");
        }
        assert!(!is_usbstream(None));
    }
}
