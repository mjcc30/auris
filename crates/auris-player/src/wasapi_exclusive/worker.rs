//! Windows WASAPI exclusive render worker loop.

use super::win::{Cmd, Send, is_device_invalidated, recover_endpoint, unwrap};
use super::{DeviceFormat, PeriodBuffers};
use crate::output::{Cons, RenderParams, RenderState, WriteOut, compute_gain, render_samples};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, mpsc};
use std::time::Duration;
use windows::Win32::Foundation::{CloseHandle, HANDLE, WAIT_OBJECT_0, WAIT_TIMEOUT};
use windows::Win32::Media::Audio::{AUDCLNT_BUFFERFLAGS_SILENT, IAudioClient, IAudioRenderClient};
use windows::Win32::System::Threading::{WaitForMultipleObjects, WaitForSingleObject};

// Worker thread, generic over the container's sample type.
// `event_mode` = true -> wait on the WASAPI event handle;
// false -> polling mode (the DAC signals nothing, we pace ourselves).
#[allow(clippy::too_many_arguments)]
pub(super) fn start_worker<T: WriteOut>(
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
            let mut render_state = RenderState::for_dac(rate, dop);
            let mut period_bufs =
                PeriodBuffers::<T>::with_capacity(buf_frames as usize, out_ch, frame_bytes);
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
                        period_bufs.ensure_capacity(buf_frames as usize, out_ch, frame_bytes);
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
                    std::thread::sleep(Duration::from_millis(20));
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
                    let w = unsafe { WaitForSingleObject(stop_ev, 0) };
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
                let buf = period_bufs.samples_mut(n, out_ch);
                let gain = compute_gain(
                    params.volume.load(Ordering::Relaxed),
                    params.max_volume.load(Ordering::Relaxed),
                    params.curve.load(Ordering::Relaxed),
                    params.vol_mode.load(Ordering::Relaxed),
                    params.muted.load(Ordering::Relaxed),
                );
                let _ = render_samples::<T>(
                    buf,
                    &mut render_state,
                    &mut cons,
                    &params.generation,
                    src_ch,
                    out_ch,
                    &params.eq,
                    &params.karaoke,
                    gain,
                    forward_browser,
                    &params.out_mode,
                    &params.browser_tx,
                    &params.frames_out,
                );
                let bytes = period_bufs.encode_le(fmt.packed24());
                match unsafe { render.GetBuffer(n as u32) } {
                    Ok(ptr) => {
                        let dst = unsafe { std::slice::from_raw_parts_mut(ptr, n * frame_bytes) };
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
