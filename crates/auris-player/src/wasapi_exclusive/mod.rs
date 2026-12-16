//! WASAPI **exclusive** output (Windows only) — "PotPlayer" behavior:
//! bit-perfect for all formats.
//!
//! cpal only opens WASAPI shared mode: the Windows audio engine
//! then resamples everything to the device's "mix format" (the DoP markers
//! are destroyed, no bit-perfect). In EXCLUSIVE mode, the application
//! talks directly to the DAC driver in the requested format: no engine in
//! between, the stream arrives intact (native PCM or DoP frames at the carrier).
//!
//! - `candidates()` picks the device format most faithful to the track
//!   (container = source bits when the DAC accepts it in exclusive mode).
//! - `ExclusiveStream` opens the endpoint in EXCLUSIVE mode in the chosen format and
//!   pushes the decoded chunks via an `IAudioRenderClient` thread. Two
//!   init modes are tried: **polling** (`hnsBufferDuration =
//!   hnsPeriodicity = device period`, without `EVENTCALLBACK` — the only form
//!   accepted by some USB DACs such as the iBasso DC03-Pro) then
//!   **event-driven** (`EVENTCALLBACK` + `SetEventHandle`, the standard form).
//! - If no format is accepted in exclusive mode -> `Err`: the caller falls back
//!   to the shared cpal path (see `output/cpal_stream.rs`).
//!
//! Off Windows: stubs (`probe_any` -> false, `open` -> Err).

#[cfg(target_os = "windows")]
mod win;
#[cfg(target_os = "windows")]
mod worker;

use crate::decoder::OutputSpec;
use crate::output::RenderParams;
use crate::wasapi_dop::MixFormat;

#[cfg(target_os = "windows")]
use win as imp;

/// Container format offered to the DAC in exclusive mode.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DeviceFormat {
    /// 16-bit PCM (2 bytes/sample).
    Pcm16,
    /// 24-bit PCM "packed" 3 bytes (the DoP standard).
    Pcm24Packed,
    /// 24-bit PCM in a 32-bit container (WAVEFORMATEXTENSIBLE, valid=24).
    Pcm24In32,
    /// 32-bit integer PCM.
    Pcm32,
    /// 32-bit IEEE float.
    F32,
}

impl DeviceFormat {
    /// Bytes per sample (per channel).
    pub fn sample_bytes(self) -> usize {
        match self {
            DeviceFormat::Pcm16 => 2,
            DeviceFormat::Pcm24Packed => 3,
            DeviceFormat::Pcm24In32 | DeviceFormat::Pcm32 | DeviceFormat::F32 => 4,
        }
    }
    /// Bytes per frame (all channels).
    pub fn frame_bytes(self, channels: u16) -> usize {
        self.sample_bytes() * channels.max(1) as usize
    }
    /// true if the 24-bit container is "packed" 3 bytes (special serialization).
    pub fn packed24(self) -> bool {
        matches!(self, DeviceFormat::Pcm24Packed)
    }
    pub fn mix(self, rate: u32, channels: u16) -> MixFormat {
        let (bits, is_float) = match self {
            DeviceFormat::Pcm16 => (16, false),
            DeviceFormat::Pcm24Packed | DeviceFormat::Pcm24In32 => (24, false),
            DeviceFormat::Pcm32 => (32, false),
            DeviceFormat::F32 => (32, true),
        };
        MixFormat {
            rate,
            channels,
            bits_per_sample: bits,
            is_float,
        }
    }
    pub fn describe(self, rate: u32, channels: u16) -> String {
        let m = self.mix(rate, channels);
        format!("exclusif {m}")
    }
}

/// Candidates (format, rate, channels) for a track spec, from most faithful to
/// most compatible. Pure: testable off Windows.
///
/// - DoP stream: carrier in 24-bit PCM (packed first, DoP standard).
/// - PCM: container = source bits if possible (bit-perfect: whole 16/24-bit
///   samples are exactly representable in f32,
///   so the f32 -> integer round trip is lossless).
pub fn candidates(spec: &OutputSpec) -> Vec<(DeviceFormat, u32, u16)> {
    let ch = spec.channels.max(1) as u16;
    let rate = spec.rate.max(1);
    let mut v = Vec::new();
    if spec.is_dsd_dop {
        v.push((DeviceFormat::Pcm24Packed, rate, ch));
        v.push((DeviceFormat::Pcm24In32, rate, ch));
        v.push((DeviceFormat::Pcm32, rate, ch));
        return v;
    }
    let rest = [
        DeviceFormat::Pcm24Packed,
        DeviceFormat::Pcm24In32,
        DeviceFormat::Pcm32,
        DeviceFormat::Pcm16,
        DeviceFormat::F32,
    ];
    let first = match spec.bits {
        16 => DeviceFormat::Pcm16,
        24 => DeviceFormat::Pcm24Packed,
        32 => DeviceFormat::Pcm32,
        _ => DeviceFormat::Pcm24In32,
    };
    v.push((first, rate, ch));
    for f in rest {
        if f != first {
            v.push((f, rate, ch));
        }
    }
    v
}

/// Number of frames corresponding to a period in hns (100 ns) at `rate` Hz.
/// Pure: testable off Windows.
pub fn period_frames(period_hns: i64, rate: u32) -> u32 {
    if period_hns <= 0 || rate == 0 {
        return 1;
    }
    ((period_hns as u128 * rate as u128) / 10_000_000).max(1) as u32
}

/// Builds the WAVEFORMATEX (or WAVEFORMATEXTENSIBLE) bytes of a candidate.
/// Pure: testable off Windows. Returns (bytes, useful length).
pub fn build_wfx(fmt: DeviceFormat, rate: u32, channels: u16) -> (Vec<u8>, usize) {
    let ch = channels.max(1);
    let (tag, container_bits, valid_bits, sub) = match fmt {
        DeviceFormat::Pcm16 => (1u16, 16u16, 0u16, None),
        DeviceFormat::Pcm24Packed => (1, 24, 0, None),
        DeviceFormat::Pcm32 => (1, 32, 0, None),
        DeviceFormat::F32 => (3, 32, 0, None),
        DeviceFormat::Pcm24In32 => (0xFFFE, 32, 24, Some(0x0000_0001u32)), // KSDATAFORMAT_SUBTYPE_PCM
    };
    let block_align = ch * (container_bits / 8);
    let avg = rate * block_align as u32;
    let mut b = Vec::with_capacity(40);
    b.extend_from_slice(&tag.to_le_bytes());
    b.extend_from_slice(&ch.to_le_bytes());
    b.extend_from_slice(&rate.to_le_bytes());
    b.extend_from_slice(&avg.to_le_bytes());
    b.extend_from_slice(&block_align.to_le_bytes());
    b.extend_from_slice(&container_bits.to_le_bytes());
    if tag == 0xFFFE {
        b.extend_from_slice(&22u16.to_le_bytes()); // cbSize
        b.extend_from_slice(&valid_bits.to_le_bytes()); // wValidBitsPerSample
        b.extend_from_slice(&0x3u32.to_le_bytes()); // dwChannelMask (stereo)
        // SubFormat GUID little-endian: Data1, Data2, Data3, Data4
        b.extend_from_slice(&sub.unwrap_or(0).to_le_bytes());
        b.extend_from_slice(&0x0000u16.to_le_bytes());
        b.extend_from_slice(&0x0010u16.to_le_bytes());
        b.extend_from_slice(&[0x80, 0x00, 0x00, 0xaa, 0x00, 0x38, 0x9b, 0x71]);
        (b, 40)
    } else {
        b.extend_from_slice(&0u16.to_le_bytes()); // cbSize
        (b, 18)
    }
}

/// Pre-allocated per-period sample and byte buffers reused by the exclusive
/// WASAPI worker loop so each period performs zero heap allocations (#606).
#[cfg(any(target_os = "windows", test))]
pub(crate) struct PeriodBuffers<T> {
    samples: Vec<T>,
    bytes: Vec<u8>,
}

#[cfg(any(target_os = "windows", test))]
impl<T: crate::output::WriteOut> PeriodBuffers<T> {
    pub(crate) fn with_capacity(max_frames: usize, out_ch: usize, frame_bytes: usize) -> Self {
        Self {
            samples: Vec::with_capacity(max_frames * out_ch),
            bytes: Vec::with_capacity(max_frames * frame_bytes),
        }
    }

    /// Ensures capacity for `max_frames` after endpoint recovery changes buffer size.
    #[cfg_attr(not(target_os = "windows"), allow(dead_code))]
    pub(crate) fn ensure_capacity(&mut self, max_frames: usize, out_ch: usize, frame_bytes: usize) {
        let need_samples = max_frames * out_ch;
        if self.samples.capacity() < need_samples {
            self.samples.reserve(need_samples - self.samples.len());
        }
        let need_bytes = max_frames * frame_bytes;
        if self.bytes.capacity() < need_bytes {
            self.bytes.reserve(need_bytes - self.bytes.len());
        }
    }

    /// Prepares the sample slice for `n` frames (`n * out_ch` elements) without
    /// reallocating while `n <= max_frames`.
    pub(crate) fn samples_mut(&mut self, n: usize, out_ch: usize) -> &mut [T] {
        self.samples.resize(n * out_ch, T::zero());
        &mut self.samples
    }

    /// Serializes the rendered samples into the reusable little-endian byte buffer.
    pub(crate) fn encode_le(&mut self, packed24: bool) -> &[u8] {
        self.bytes.clear();
        for &s in &self.samples {
            s.push_le(&mut self.bytes, packed24);
        }
        &self.bytes
    }
}

/// Probes without opening a stream: true if the device accepts AT LEAST one format
/// in EXCLUSIVE mode (IsFormatSupported only, no Initialize).
pub fn probe_any(device_name: Option<&str>) -> bool {
    imp::probe_any(device_name)
}

/// Opens the device in EXCLUSIVE mode in the best format for `spec`.
/// On failure, returns the `Cons` intact to fall back to the cpal path.
pub fn open(
    device_name: Option<&str>,
    spec: &OutputSpec,
    cons: crate::output::Cons,
    params: RenderParams,
) -> Result<ExclusiveStream, (String, crate::output::Cons)> {
    imp::open(device_name, spec, cons, params).map(|inner| ExclusiveStream { inner })
}

pub struct ExclusiveStream {
    inner: imp::ExclusiveStream,
}

impl ExclusiveStream {
    pub fn pause(&self) {
        self.inner.pause()
    }
    pub fn resume(&self) {
        self.inner.resume()
    }
    /// Releases the device (Stop + thread shutdown).
    pub fn stop(&mut self) {
        self.inner.stop()
    }
    /// Description of the active backend, e.g. "exclusive 176400 Hz, 24-bit PCM, 2 ch".
    pub fn label(&self) -> String {
        self.inner.label()
    }
    pub fn format(&self) -> (DeviceFormat, u32, u16) {
        self.inner.format()
    }
    /// true if the exclusive stream was definitively invalidated (device
    /// unplugged / taken over by another application) and its worker stopped.
    pub fn is_dead(&self) -> bool {
        self.inner.is_dead()
    }
}

impl Drop for ExclusiveStream {
    fn drop(&mut self) {
        self.inner.stop();
    }
}

#[cfg(not(target_os = "windows"))]
mod imp {
    use super::DeviceFormat;
    use crate::decoder::OutputSpec;
    use crate::output::{Cons, RenderParams};

    pub struct ExclusiveStream;

    impl ExclusiveStream {
        pub fn pause(&self) {}
        pub fn resume(&self) {}
        pub fn stop(&mut self) {}
        pub fn label(&self) -> String {
            String::new()
        }
        pub fn format(&self) -> (DeviceFormat, u32, u16) {
            (DeviceFormat::F32, 0, 0)
        }
        pub fn is_dead(&self) -> bool {
            false
        }
    }

    pub fn probe_any(_device_name: Option<&str>) -> bool {
        false
    }

    pub fn open(
        _device_name: Option<&str>,
        _spec: &OutputSpec,
        cons: Cons,
        _params: RenderParams,
    ) -> Result<ExclusiveStream, (String, Cons)> {
        Err((
            "mode exclusif WASAPI disponible sous Windows uniquement".into(),
            cons,
        ))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn spec_pcm(rate: u32, bits: u8) -> OutputSpec {
        OutputSpec {
            rate,
            channels: 2,
            bits,
            is_dsd_dop: false,
        }
    }

    #[test]
    fn candidates_dop_porteuse_24_bits_packed_dabord() {
        let c = candidates(&OutputSpec {
            rate: 176_400,
            channels: 2,
            bits: 24,
            is_dsd_dop: true,
        });
        assert_eq!(c[0], (DeviceFormat::Pcm24Packed, 176_400, 2));
        assert!(c.iter().all(|(_, r, _)| *r == 176_400));
    }

    #[test]
    fn candidates_pcm16_prefere_le_conteneur_16_bits() {
        let c = candidates(&spec_pcm(44_100, 16));
        assert_eq!(c[0], (DeviceFormat::Pcm16, 44_100, 2));
    }

    #[test]
    fn candidates_pcm24_prefere_le_24_bits_packed() {
        let c = candidates(&spec_pcm(96_000, 24));
        assert_eq!(c[0], (DeviceFormat::Pcm24Packed, 96_000, 2));
        // all candidates at the same rate (no resampling)
        assert!(c.iter().all(|(_, r, _)| *r == 96_000));
    }

    #[test]
    fn wfx_pcm24_packed_18_octets() {
        let (b, len) = build_wfx(DeviceFormat::Pcm24Packed, 176_400, 2);
        assert_eq!(len, 18);
        assert_eq!(u16::from_le_bytes([b[0], b[1]]), 1); // WAVE_FORMAT_PCM
        assert_eq!(u16::from_le_bytes([b[2], b[3]]), 2);
        assert_eq!(u32::from_le_bytes([b[4], b[5], b[6], b[7]]), 176_400);
        assert_eq!(u16::from_le_bytes([b[12], b[13]]), 6); // block align
        assert_eq!(u16::from_le_bytes([b[14], b[15]]), 24); // bits
    }

    #[test]
    fn wfx_extensible_24in32_40_octets_guid_pcm() {
        let (b, len) = build_wfx(DeviceFormat::Pcm24In32, 176_400, 2);
        assert_eq!(len, 40);
        assert_eq!(u16::from_le_bytes([b[0], b[1]]), 0xFFFE);
        assert_eq!(u16::from_le_bytes([b[14], b[15]]), 32); // 32-bit container
        assert_eq!(u16::from_le_bytes([b[16], b[17]]), 22); // cbSize
        assert_eq!(u16::from_le_bytes([b[18], b[19]]), 24); // valid bits
        assert_eq!(
            &b[24..40],
            &[
                1, 0, 0, 0, 0, 0, 0x10, 0, 0x80, 0, 0, 0xaa, 0, 0x38, 0x9b, 0x71
            ]
        ); // KSDATAFORMAT_SUBTYPE_PCM
    }

    #[test]
    fn period_frames_conversion_hns() {
        // 10 ms at 48000 Hz = 480 frames; 3 ms at 176400 Hz = 529 frames.
        assert_eq!(period_frames(100_000, 48_000), 480);
        assert_eq!(period_frames(30_000, 176_400), 529);
        assert_eq!(period_frames(0, 48_000), 1);
        assert_eq!(period_frames(100_000, 0), 1);
    }

    #[test]
    fn frame_bytes() {
        assert_eq!(DeviceFormat::Pcm16.frame_bytes(2), 4);
        assert_eq!(DeviceFormat::Pcm24Packed.frame_bytes(2), 6);
        assert_eq!(DeviceFormat::Pcm24In32.frame_bytes(2), 8);
        assert_eq!(DeviceFormat::F32.frame_bytes(2), 8);
    }

    #[test]
    fn describe_inclus_taux_et_bits() {
        assert_eq!(
            DeviceFormat::Pcm24Packed.describe(176_400, 2),
            "exclusif 176400 Hz, 24 bits PCM, 2 ch"
        );
    }

    #[cfg(not(target_os = "windows"))]
    #[test]
    fn stub_hors_windows() {
        assert!(!probe_any(None));
    }

    #[test]
    fn period_buffers_reutilise_tampons_zero_allocation_606() {
        let max_frames = 512;
        let out_ch = 2;
        let frame_bytes = DeviceFormat::Pcm24Packed.frame_bytes(out_ch as u16);
        let mut bufs = PeriodBuffers::<i32>::with_capacity(max_frames, out_ch, frame_bytes);
        let samples_ptr = bufs.samples.as_ptr();
        let bytes_ptr = bufs.bytes.as_ptr();

        for iter in 0..50usize {
            let n = 32 + (iter * 17) % (max_frames - 32);
            let (len, allocs, deallocs) = crate::test_alloc::count_heap_ops(|| {
                let s = bufs.samples_mut(n, out_ch);
                for (i, slot) in s.iter_mut().enumerate() {
                    *slot = (i as i32) << 8;
                }
                bufs.encode_le(true).len()
            });
            assert_eq!(len, n * frame_bytes);
            assert_eq!(allocs, 0, "WASAPI period #{iter} allocated {allocs} times");
            assert_eq!(
                deallocs, 0,
                "WASAPI period #{iter} deallocated {deallocs} times"
            );
        }
        assert_eq!(bufs.samples.as_ptr(), samples_ptr);
        assert_eq!(bufs.bytes.as_ptr(), bytes_ptr);
    }
}
