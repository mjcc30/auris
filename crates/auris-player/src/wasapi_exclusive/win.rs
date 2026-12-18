//! Windows WASAPI exclusive endpoint setup, probing, and invalidation recovery.

use super::worker::start_worker;
use super::{DeviceFormat, build_wfx, candidates};
use crate::decoder::OutputSpec;
use crate::output::{Cons, RenderParams};
use crate::wasapi_dop::{ComGuard, find_device_by_name};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, mpsc};
use std::time::Duration;
use windows::Win32::Foundation::{CloseHandle, HANDLE, WAIT_OBJECT_0};
use windows::Win32::Media::Audio::{
    AUDCLNT_SHAREMODE_EXCLUSIVE, AUDCLNT_STREAMFLAGS_EVENTCALLBACK, IAudioClient,
    IAudioRenderClient, WAVEFORMATEX,
};
use windows::Win32::System::Com::CLSCTX_ALL;
use windows::Win32::System::Threading::{CreateEventW, WaitForSingleObject};

/// Aligned buffer to cast to *const WAVEFORMATEX (align 4).
#[repr(C, align(4))]
struct WfxBuf([u8; 40]);

/// Send wrapper for COM handles/pointers: the apartment is initialized in
/// COINIT_MULTITHREADED, so cross-thread use is safe.
pub(super) struct Send<T>(pub(super) T);
unsafe impl<T> std::marker::Send for Send<T> {}

// Unwrap the wrapper by function call: the precise capture (edition 2021)
// then takes the whole variable (Send) and not the inner field.
pub(super) fn unwrap<T>(w: Send<T>) -> T {
    w.0
}

fn wfx_ptr(fmt: DeviceFormat, rate: u32, ch: u16) -> (WfxBuf, usize) {
    let (bytes, len) = build_wfx(fmt, rate, ch);
    let mut buf = WfxBuf([0u8; 40]);
    buf.0[..len].copy_from_slice(&bytes);
    (buf, len)
}

pub(super) enum Cmd {
    Pause,
    Resume,
    Stop,
}

/// AUDCLNT_E_DEVICE_INVALIDATED: the device was unplugged, disabled or
/// taken over by another application mid-stream. Any operation on
/// the old IAudioClient then returns this error in a loop.
const AUDCLNT_E_DEVICE_INVALIDATED: i32 = 0x8889_0004u32 as i32;

pub(super) fn is_device_invalidated(e: &windows::core::Error) -> bool {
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
            if unsafe { client.IsFormatSupported(AUDCLNT_SHAREMODE_EXCLUSIVE, wfx, None) }.is_ok() {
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
        if unsafe { client.Initialize(AUDCLNT_SHAREMODE_EXCLUSIVE, 0, p, p, wfx, None) }.is_ok() {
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
        if let Some((event_mode, period, buf_frames)) = try_init(&client, fmt, rate, ch, &periods) {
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
    if let Some(ev) = event
        && let Err(e) = unsafe { client.SetEventHandle(ev) }
    {
        let _ = unsafe { CloseHandle(ev) };
        let _ = unsafe { CloseHandle(stop_ev) };
        fail!(format!("SetEventHandle: {e}"));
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

/// Replaces the endpoint after AUDCLNT_E_DEVICE_INVALIDATED: tries to
/// reopen the device for ~10 s, then updates all the worker fields.
/// false = device gone for good (or Stop requested meanwhile).
#[allow(clippy::too_many_arguments)]
pub(super) fn recover_endpoint(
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
