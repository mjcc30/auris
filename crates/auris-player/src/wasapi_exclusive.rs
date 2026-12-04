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
//!   to the shared cpal path (see `output.rs`).
//!
//! Off Windows: stubs (`probe_any` -> false, `open` -> Err).

use crate::decoder::OutputSpec;
use crate::output::RenderParams;
use crate::wasapi_dop::MixFormat;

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

// ---------------------------------------------------------------------------
// Windows implementation
// ---------------------------------------------------------------------------

#[cfg(target_os = "windows")]
mod imp {
    use super::{build_wfx, candidates, DeviceFormat};
    use crate::decoder::OutputSpec;
    use crate::eq::EqProcessor;
    use crate::output::{compute_gain, render_samples, Cons, RenderParams, Stash, WriteOut};
    use crate::wasapi_dop::{find_device_by_name, ComGuard};
    use std::sync::atomic::{AtomicBool, Ordering};
    use std::sync::{mpsc, Arc};
    use std::time::Duration;
    use windows::core::GUID;
    use windows::Win32::Foundation::CloseHandle;
    use windows::Win32::Foundation::{HANDLE, WAIT_OBJECT_0, WAIT_TIMEOUT};
    use windows::Win32::Media::Audio::{
        IAudioClient, IAudioRenderClient, AUDCLNT_BUFFERFLAGS_SILENT, AUDCLNT_SHAREMODE_EXCLUSIVE,
        AUDCLNT_STREAMFLAGS_EVENTCALLBACK, WAVEFORMATEX,
    };
    use windows::Win32::System::Com::CLSCTX_ALL;
    use windows::Win32::System::Threading::{
        CreateEventW, WaitForMultipleObjects, WaitForSingleObject,
    };

    /// Aligned buffer to cast to *const WAVEFORMATEX (align 4).
    #[repr(C, align(4))]
    struct WfxBuf([u8; 40]);

    /// Send wrapper for COM handles/pointers: the apartment is initialized in
    /// COINIT_MULTITHREADED, so cross-thread use is safe.
    struct Send<T>(T);
    unsafe impl<T> std::marker::Send for Send<T> {}

    // Unwrap the wrapper by function call: the precise capture (edition 2021)
    // then takes the whole variable (Send) and not the inner field.
    fn unwrap<T>(w: Send<T>) -> T {
        w.0
    }

    fn wfx_ptr(fmt: DeviceFormat, rate: u32, ch: u16) -> (WfxBuf, usize) {
        let (bytes, len) = build_wfx(fmt, rate, ch);
        let mut buf = WfxBuf([0u8; 40]);
        buf.0[..len].copy_from_slice(&bytes);
        (buf, len)
    }

    enum Cmd {
        Pause,
        Resume,
        Stop,
    }

    /// AUDCLNT_E_DEVICE_INVALIDATED: the device was unplugged, disabled or
    /// taken over by another application mid-stream. Any operation on
    /// the old IAudioClient then returns this error in a loop.
    const AUDCLNT_E_DEVICE_INVALIDATED: i32 = 0x8889_0004u32 as i32;

    fn is_device_invalidated(e: &windows::core::Error) -> bool {
        e.code().0 == AUDCLNT_E_DEVICE_INVALIDATED
    }

    pub struct ExclusiveStream {
        cmd_tx: mpsc::Sender<Cmd>,
        stop_ev: Send<HANDLE>,
        handle: Option<std::thread::JoinHandle<()>>,
        label: String,
        fmt: DeviceFormat,
        rate: u32,
        channels: u16,
        /// Set by the worker if the device is gone for good.
        dead: Arc<AtomicBool>,
    }

    impl ExclusiveStream {
        pub fn pause(&self) {
            let _ = self.cmd_tx.send(Cmd::Pause);
        }
        pub fn resume(&self) {
            let _ = self.cmd_tx.send(Cmd::Resume);
        }
        pub fn stop(&mut self) {
            let _ = self.cmd_tx.send(Cmd::Stop);
            let _ = unsafe { windows::Win32::System::Threading::SetEvent(self.stop_ev.0) };
            if let Some(h) = self.handle.take() {
                let _ = h.join();
            }
            let _ = unsafe { CloseHandle(self.stop_ev.0) };
        }
        pub fn label(&self) -> String {
            self.label.clone()
        }
        pub fn format(&self) -> (DeviceFormat, u32, u16) {
            (self.fmt, self.rate, self.channels)
        }
        pub fn is_dead(&self) -> bool {
            self.dead.load(Ordering::Relaxed)
        }
    }

    pub fn probe_any(device_name: Option<&str>) -> bool {
        let Ok(_guard) = ComGuard::new() else {
            return false;
        };
        let Ok(dev) = (unsafe { find_device_by_name(device_name) }) else {
            return false;
        };
        let Ok(client) = (unsafe { dev.Activate::<IAudioClient>(CLSCTX_ALL, None) }) else {
            return false;
        };
        for fmt in [
            DeviceFormat::Pcm16,
            DeviceFormat::Pcm24Packed,
            DeviceFormat::Pcm32,
            DeviceFormat::F32,
        ] {
            for rate in [44_100u32, 48_000, 96_000, 176_400, 192_000] {
                let (buf, len) = wfx_ptr(fmt, rate, 2);
                let wfx = unsafe { &*(buf.0.as_ptr() as *const WAVEFORMATEX) };
                let _ = len;
                // In EXCLUSIVE mode, pClosestMatch MUST be NULL:
                // S_OK = format accepted as-is, otherwise error.
                if unsafe { client.IsFormatSupported(AUDCLNT_SHAREMODE_EXCLUSIVE, wfx, None) }
                    .is_ok()
                {
                    return true;
                }
            }
        }
        false
    }

    /// Initializes `client` in EXCLUSIVE mode in format (fmt, rate, ch): first in
    /// POLLING (buffer == periodicity, without EVENTCALLBACK — the only form
    /// accepted by some USB DACs such as the iBasso DC03-Pro), then in
    /// EVENTCALLBACK (buffer = 2 periods, standard form). Returns
    /// (event_mode, chosen period, buffer size in frames).
    fn try_init(
        client: &IAudioClient,
        fmt: DeviceFormat,
        rate: u32,
        ch: u16,
        periods: &[i64],
    ) -> Option<(bool, i64, u32)> {
        let (buf, _len) = wfx_ptr(fmt, rate, ch);
        let wfx = unsafe { &*(buf.0.as_ptr() as *const WAVEFORMATEX) };
        // 1) POLLING: no EVENTCALLBACK flag, buffer == periodicity.
        for &p in periods {
            if unsafe { client.Initialize(AUDCLNT_SHAREMODE_EXCLUSIVE, 0, p, p, wfx, None) }.is_ok()
            {
                let n = unsafe { client.GetBufferSize() }.ok()?;
                return Some((false, p, n));
            }
        }
        // 2) EVENTCALLBACK: buffer = 2 periods, periodicity = 1 period.
        for &p in periods {
            if unsafe {
                client.Initialize(
                    AUDCLNT_SHAREMODE_EXCLUSIVE,
                    AUDCLNT_STREAMFLAGS_EVENTCALLBACK,
                    2 * p,
                    p,
                    wfx,
                    None,
                )
            }
            .is_ok()
            {
                let n = unsafe { client.GetBufferSize() }.ok()?;
                return Some((true, p, n));
            }
        }
        None
    }

    /// Reopens the endpoint after AUDCLNT_E_DEVICE_INVALIDATED: re-enumerates the
    /// device, reactivates the IAudioClient and reinitializes in the same format.
    /// Returns (client, render, event, event_mode, buf_frames, period).
    fn reopen_endpoint(
        device_name: Option<&str>,
        fmt: DeviceFormat,
        rate: u32,
        ch: u16,
    ) -> Option<(
        IAudioClient,
        IAudioRenderClient,
        Option<HANDLE>,
        bool,
        u32,
        i64,
    )> {
        let _guard = ComGuard::new().ok()?;
        let dev = unsafe { find_device_by_name(device_name) }.ok()?;
        let client: IAudioClient = unsafe { dev.Activate(CLSCTX_ALL, None) }.ok()?;
        let mut def_period: i64 = 0;
        let mut min_period: i64 = 0;
        let _ = unsafe { client.GetDevicePeriod(Some(&mut def_period), Some(&mut min_period)) };
        let mut periods: Vec<i64> = Vec::new();
        for p in [def_period, min_period, def_period / 2] {
            if p > 0 && !periods.contains(&p) {
                periods.push(p);
            }
        }
        if periods.is_empty() {
            periods.push(100_000); // 10 ms default
        }
        let (event_mode, period, buf_frames) = try_init(&client, fmt, rate, ch, &periods)?;
        let event = if event_mode {
            let ev = unsafe { CreateEventW(None, false, false, None) }.ok()?;
            unsafe { client.SetEventHandle(ev) }.ok()?;
            Some(ev)
        } else {
            None
        };
        let render: IAudioRenderClient = unsafe { client.GetService() }.ok()?;
        unsafe { client.Start() }.ok()?;
        Some((client, render, event, event_mode, buf_frames, period))
    }

    /// Tries to reopen the endpoint for ~10 s (20 x 500 ms) after invalidation.
    /// None = device gone for good or Stop requested meanwhile.
    fn try_recover(
        device_name: Option<&str>,
        fmt: DeviceFormat,
        rate: u32,
        ch: u16,
        stop_ev: HANDLE,
    ) -> Option<(
        IAudioClient,
        IAudioRenderClient,
        Option<HANDLE>,
        bool,
        u32,
        i64,
    )> {
        for attempt in 0..20u32 {
            if unsafe { WaitForSingleObject(stop_ev, 0) } == WAIT_OBJECT_0 {
                return None;
            }
            if attempt > 0 {
                std::thread::sleep(Duration::from_millis(500));
            }
            if let Some(x) = reopen_endpoint(device_name, fmt, rate, ch) {
                tracing::warn!(
                    "wasapi exclusif: périphérique invalidé — endpoint rouvert (tentative {attempt})"
                );
                return Some(x);
            }
        }
        tracing::error!(
            "wasapi exclusif: périphérique invalidé et introuvable après 10 s — arrêt du flux exclusif"
        );
        None
    }

    pub fn open(
        device_name: Option<&str>,
        spec: &OutputSpec,
        cons: Cons,
        params: RenderParams,
    ) -> Result<ExclusiveStream, (String, Cons)> {
        macro_rules! fail {
            ($e:expr) => {
                return Err((($e).to_string(), cons))
            };
        }
        let _guard = match ComGuard::new() {
            Ok(g) => g,
            Err(e) => fail!(format!("COM: {e}")),
        };
        let dev = match unsafe { find_device_by_name(device_name) } {
            Ok(d) => d,
            Err(e) => fail!(e),
        };
        let client: IAudioClient = match unsafe { dev.Activate(CLSCTX_ALL, None) } {
            Ok(c) => c,
            Err(e) => fail!(format!("Activate: {e}")),
        };

        // Device periods (hns, 100 ns): polling mode requires
        // hnsBufferDuration == hnsPeriodicity; we try the default period
        // (10 ms) then the min period, some USB cards only accept
        // one of the two.
        let mut def_period: i64 = 0;
        let mut min_period: i64 = 0;
        let _ = unsafe { client.GetDevicePeriod(Some(&mut def_period), Some(&mut min_period)) };
        let mut periods: Vec<i64> = Vec::new();
        for p in [def_period, min_period, def_period / 2] {
            if p > 0 && !periods.contains(&p) {
                periods.push(p);
            }
        }
        if periods.is_empty() {
            periods.push(100_000); // 10 ms default
        }

        // Try each candidate in EXCLUSIVE via try_init (POLLING first,
        // then EVENTCALLBACK — standard form for other DACs).
        let mut opened: Option<(DeviceFormat, u32, u16, bool, i64, u32)> = None;
        for (fmt, rate, ch) in candidates(spec) {
            let (buf, _len) = wfx_ptr(fmt, rate, ch);
            let wfx = unsafe { &*(buf.0.as_ptr() as *const WAVEFORMATEX) };
            // IsFormatSupported is purely advisory: some drivers
            // (iBasso DC03-Pro) answer UNSUPPORTED_FORMAT for 24-bit
            // at 176400 Hz while Initialize accepts it. So we try
            // Initialize anyway — it is the one that rules.
            let sup = unsafe { client.IsFormatSupported(AUDCLNT_SHAREMODE_EXCLUSIVE, wfx, None) };
            if sup.is_err() {
                tracing::debug!(
                    "exclusif: IsFormatSupported refuse {fmt:?} {rate} Hz (continue quand meme)"
                );
            }
            if let Some((event_mode, period, buf_frames)) =
                try_init(&client, fmt, rate, ch, &periods)
            {
                opened = Some((fmt, rate, ch, event_mode, period, buf_frames));
                break;
            }
        }
        let (fmt, rate, ch, event_mode, period_hns, buf_frames) = match opened {
            Some(x) => x,
            None => fail!(format!(
                "aucun format accepté en mode EXCLUSIF sur '{}' pour {} Hz",
                device_name.unwrap_or("défaut"),
                spec.rate
            )),
        };
        // The event handle only exists in event-driven mode.
        let event = if event_mode {
            match unsafe { CreateEventW(None, false, false, None) } {
                Ok(h) => Some(h),
                Err(e) => fail!(format!("CreateEventW: {e}")),
            }
        } else {
            None
        };
        let stop_ev = match unsafe { CreateEventW(None, false, false, None) } {
            Ok(h) => h,
            Err(e) => fail!(format!("CreateEventW(stop): {e}")),
        };
        if let Some(ev) = event {
            if let Err(e) = unsafe { client.SetEventHandle(ev) } {
                let _ = unsafe { CloseHandle(ev) };
                let _ = unsafe { CloseHandle(stop_ev) };
                fail!(format!("SetEventHandle: {e}"));
            }
        }
        let render: IAudioRenderClient = match unsafe { client.GetService() } {
            Ok(r) => r,
            Err(e) => fail!(format!("GetService(render): {e}")),
        };
        if let Err(e) = unsafe { client.Start() } {
            fail!(format!("Start: {e}"));
        }

        let (cmd_tx, cmd_rx) = mpsc::channel::<Cmd>();
        let frame_bytes = fmt.frame_bytes(ch);
        let out_ch = ch as usize;
        let src_ch = spec.channels.max(1) as usize;
        let dop = spec.is_dsd_dop;
        let label = fmt.describe(rate, ch);
        let dead = Arc::new(AtomicBool::new(false));
        let dev_name = device_name.map(str::to_owned);

        // Dispatch of the worker thread on the container's sample type.
        // COM handles/objects are wrapped in Send (MTA apartment).
        let handle = match fmt {
            DeviceFormat::Pcm16 => start_worker::<i16>(
                fmt,
                rate,
                ch,
                buf_frames,
                frame_bytes,
                out_ch,
                src_ch,
                dop,
                event_mode,
                period_hns,
                event,
                stop_ev,
                cmd_rx,
                cons,
                params,
                client,
                render,
                dev_name.clone(),
                dead.clone(),
            ),
            DeviceFormat::Pcm24Packed | DeviceFormat::Pcm24In32 | DeviceFormat::Pcm32 => {
                start_worker::<i32>(
                    fmt,
                    rate,
                    ch,
                    buf_frames,
                    frame_bytes,
                    out_ch,
                    src_ch,
                    dop,
                    event_mode,
                    period_hns,
                    event,
                    stop_ev,
                    cmd_rx,
                    cons,
                    params,
                    client,
                    render,
                    dev_name.clone(),
                    dead.clone(),
                )
            }
            DeviceFormat::F32 => start_worker::<f32>(
                fmt,
                rate,
                ch,
                buf_frames,
                frame_bytes,
                out_ch,
                src_ch,
                dop,
                event_mode,
                period_hns,
                event,
                stop_ev,
                cmd_rx,
                cons,
                params,
                client,
                render,
                dev_name.clone(),
                dead.clone(),
            ),
        };
        Ok(ExclusiveStream {
            cmd_tx,
            stop_ev: Send(stop_ev),
            handle: Some(handle),
            label,
            fmt,
            rate,
            channels: ch,
            dead,
        })
    }

    // Worker thread, generic over the container's sample type.
    // `event_mode` = true -> wait on the WASAPI event handle;
    // false -> polling mode (the DAC signals nothing, we pace ourselves).
    /// Replaces the endpoint after AUDCLNT_E_DEVICE_INVALIDATED: tries to
    /// reopen the device for ~10 s, then updates all the worker fields.
    /// false = device gone for good (or Stop requested meanwhile).
    #[allow(clippy::too_many_arguments)]
    fn recover_endpoint(
        device_name: Option<&str>,
        fmt: DeviceFormat,
        rate: u32,
        ch: u16,
        stop_ev: HANDLE,
        client: &mut IAudioClient,
        render: &mut IAudioRenderClient,
        event: &mut Option<HANDLE>,
        event_mode: &mut bool,
        buf_frames: &mut u32,
        period_hns: &mut i64,
        period_frames: &mut u32,
        nap: &mut Duration,
    ) -> bool {
        // Clean stop of the old client and close of the old event
        // handle before releasing the COM objects.
        let _ = unsafe { client.Stop() };
        if let Some(ev) = event.take() {
            let _ = unsafe { CloseHandle(ev) };
        }
        match try_recover(device_name, fmt, rate, ch, stop_ev) {
            Some((c, r, ev, em, bf, p)) => {
                *client = c;
                *render = r;
                *event = ev;
                *event_mode = em;
                *buf_frames = bf;
                *period_hns = p;
                *period_frames = super::period_frames(p, rate);
                *nap = Duration::from_micros(((p as u64) / 40).max(100));
                true
            }
            None => false,
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn start_worker<T: WriteOut>(
        fmt: DeviceFormat,
        rate: u32,
        ch: u16,
        buf_frames: u32,
        frame_bytes: usize,
        out_ch: usize,
        src_ch: usize,
        dop: bool,
        event_mode: bool,
        period_hns: i64,
        event: Option<HANDLE>,
        stop_ev: HANDLE,
        cmd_rx: mpsc::Receiver<Cmd>,
        cons: Cons,
        params: RenderParams,
        client: IAudioClient,
        render: IAudioRenderClient,
        device_name: Option<String>,
        dead: Arc<AtomicBool>,
    ) -> std::thread::JoinHandle<()> {
        let client = Send(client);
        let render = Send(render);
        let event = Send(event);
        let stop_ev = Send(stop_ev);
        let cons = Send(cons);
        std::thread::Builder::new()
            .name("auris-wasapi-exclusive".into())
            .spawn(move || {
                let mut client = unwrap(client);
                let mut render = unwrap(render);
                let mut event = unwrap(event);
                let stop_ev = unwrap(stop_ev);
                let mut cons = unwrap(cons);
                let mut event_mode = event_mode;
                let mut buf_frames = buf_frames;
                let mut period_hns = period_hns;
                let forward_browser = !dop;
                let mut eq_proc = EqProcessor::new();
                let mut stash: Option<Stash> = None;
                let mut paused = false;
                // In polling mode we push at most ~1 period per iteration;
                // below a threshold we sleep a quarter of a period.
                let mut period_frames = super::period_frames(period_hns, rate);
                let mut nap = Duration::from_micros(((period_hns as u64) / 40).max(100));
                let close_event = |ev: Option<HANDLE>| {
                    if let Some(ev) = ev {
                        let _ = unsafe { CloseHandle(ev) };
                    }
                };
                // AUDCLNT_E_DEVICE_INVALIDATED (device unplugged/taken over):
                // we try to reopen the endpoint, otherwise we mark the stream dead
                // and stop the worker instead of spamming the error in a loop.
                macro_rules! on_invalidated {
                    ($where:literal) => {{
                        tracing::warn!(
                            "wasapi exclusif: device invalidé ({}) — tentative de réouverture",
                            $where
                        );
                        if recover_endpoint(
                            device_name.as_deref(),
                            fmt,
                            rate,
                            ch,
                            stop_ev,
                            &mut client,
                            &mut render,
                            &mut event,
                            &mut event_mode,
                            &mut buf_frames,
                            &mut period_hns,
                            &mut period_frames,
                            &mut nap,
                        ) {
                            continue;
                        }
                        dead.store(true, Ordering::Relaxed);
                        let _ = unsafe { client.Stop() };
                        close_event(event);
                        return;
                    }};
                }
                loop {
                    while let Ok(c) = cmd_rx.try_recv() {
                        match c {
                            Cmd::Stop => {
                                let _ = unsafe { client.Stop() };
                                close_event(event);
                                return;
                            }
                            Cmd::Pause => {
                                if !paused {
                                    let _ = unsafe { client.Stop() };
                                    paused = true;
                                }
                            }
                            Cmd::Resume => {
                                if paused {
                                    let _ = unsafe { client.Start() };
                                    paused = false;
                                }
                            }
                        }
                    }
                    if paused {
                        std::thread::sleep(std::time::Duration::from_millis(20));
                        continue;
                    }
                    if event_mode {
                        let Some(ev) = event else {
                            // Broken invariant (should not happen): we
                            // fall back to the polling pace.
                            std::thread::sleep(nap);
                            continue;
                        };
                        let handles = [stop_ev, ev];
                        let w = unsafe { WaitForMultipleObjects(&handles, false, 50) };
                        if w == WAIT_OBJECT_0 {
                            let _ = unsafe { client.Stop() };
                            close_event(event);
                            return;
                        }
                        if w == WAIT_TIMEOUT {
                            continue;
                        }
                    } else {
                        // Polling mode: non-blocking stop, then pacing.
                        let w = unsafe {
                            windows::Win32::System::Threading::WaitForSingleObject(stop_ev, 0)
                        };
                        if w == WAIT_OBJECT_0 {
                            let _ = unsafe { client.Stop() };
                            return;
                        }
                    }
                    let padding = match unsafe { client.GetCurrentPadding() } {
                        Ok(p) => p,
                        Err(e) if is_device_invalidated(&e) => on_invalidated!("GetCurrentPadding"),
                        Err(_) => 0,
                    };
                    let writable = (buf_frames.saturating_sub(padding)) as usize;
                    let n = if event_mode {
                        writable
                    } else {
                        writable.min(period_frames as usize)
                    };
                    if n == 0 || (!event_mode && n < 32) {
                        if !event_mode {
                            std::thread::sleep(nap);
                        }
                        continue;
                    }
                    let mut buf = vec![T::zero(); n * out_ch];
                    let gain = compute_gain(
                        params.volume.load(Ordering::Relaxed),
                        params.max_volume.load(Ordering::Relaxed),
                        params.curve.load(Ordering::Relaxed),
                        params.vol_mode.load(Ordering::Relaxed),
                        params.muted.load(Ordering::Relaxed),
                    );
                    let _ = render_samples::<T>(
                        &mut buf,
                        &mut stash,
                        &mut cons,
                        &params.gen,
                        src_ch,
                        out_ch,
                        &params.eq,
                        &mut eq_proc,
                        rate,
                        &params.karaoke,
                        gain,
                        forward_browser,
                        &params.out_mode,
                        &params.browser_tx,
                        &params.frames_out,
                    );
                    let mut bytes = Vec::with_capacity(n * frame_bytes);
                    let packed = fmt.packed24();
                    for s in &buf {
                        s.push_le(&mut bytes, packed);
                    }
                    match unsafe { render.GetBuffer(n as u32) } {
                        Ok(ptr) => {
                            let dst =
                                unsafe { std::slice::from_raw_parts_mut(ptr, n * frame_bytes) };
                            let copy = bytes.len().min(dst.len());
                            dst[..copy].copy_from_slice(&bytes[..copy]);
                            for b in &mut dst[copy..] {
                                *b = 0;
                            }
                            let flags: u32 = if copy == 0 {
                                AUDCLNT_BUFFERFLAGS_SILENT.0 as u32
                            } else {
                                0
                            };
                            let _ = unsafe { render.ReleaseBuffer(n as u32, flags) };
                        }
                        Err(e) if is_device_invalidated(&e) => on_invalidated!("GetBuffer"),
                        Err(e) => {
                            tracing::error!("wasapi exclusif: GetBuffer: {e}");
                            std::thread::sleep(Duration::from_millis(10));
                        }
                    }
                }
            })
            .expect("spawn worker wasapi exclusif")
    }

    // Re-export for internal tests
    #[allow(dead_code)]
    fn _guid() -> GUID {
        GUID::zeroed()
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
            &[1, 0, 0, 0, 0, 0, 0x10, 0, 0x80, 0, 0, 0xaa, 0, 0x38, 0x9b, 0x71]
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
}
