//! Native DSD output (#756): raw `DSD_U32_BE` / `DSD_U32_LE` on the ALSA
//! `hw:` device (Linux), up to DSD512, past the DSD256 limit of DoP.
//!
//! The engine still produces DoP (decoder, mixer and seek unchanged); this
//! output unwraps it with `dsd_native::pack_dop`, bit-exact, so the DAC gets
//! the file's DSD bits with no DoP marker and no resampling. Off Linux, or
//! when the card does not expose a DSD format, `open` fails with the reason
//! and the caller falls back to DoP, then PCM.

use std::sync::atomic::{AtomicU64, Ordering};

use ringbuf::traits::Consumer;

use super::Cons;
use super::live::LiveStream;
use crate::decoder::ChunkData;

/// DSD idle pattern: silence for the DAC (0x00 would be full negative DC).
const SILENCE: u8 = 0x69;

/// `hw:` id of the card behind a cpal ALSA pcm id (`front:CARD=ZD3,DEV=0`,
/// `sysdefault:CARD=ZD3`, `hw:1,0`). `None` for a card-less plugin
/// (`default`, `pipewire`), which cannot carry raw DSD.
#[cfg_attr(not(target_os = "linux"), allow(dead_code))]
pub(crate) fn hw_pcm_id(pcm_id: &str) -> Option<String> {
    let (_, args) = pcm_id.split_once(':')?;
    let (mut card, mut dev) = (None, "0");
    for (i, arg) in args.split(',').map(str::trim).enumerate() {
        match (arg.split_once('='), i) {
            (Some(("CARD", v)), _) => card = Some(v),
            (Some(("DEV", v)), _) => dev = v,
            (None, 0) => card = Some(arg),
            (None, 1) => dev = arg,
            _ => {}
        }
    }
    Some(format!(
        "hw:CARD={},DEV={dev}",
        card.filter(|c| !c.is_empty())?
    ))
}

/// Real-time half of the output thread: DoP chunks in, one period of
/// `DSD_U32` bytes out. Buffers are sized once in `new`.
#[cfg_attr(not(target_os = "linux"), allow(dead_code))]
pub(crate) struct DsdFeed {
    channels: usize,
    little_endian: bool,
    /// DoP samples waiting to be packed: one period, plus an odd frame kept
    /// for the next one (two DoP frames make one output frame).
    dop: Vec<i32>,
    filled: usize,
    stash: Option<(Vec<i32>, usize)>,
}

#[cfg_attr(not(target_os = "linux"), allow(dead_code))]
impl DsdFeed {
    pub(crate) fn new(channels: usize, period_frames: usize, little_endian: bool) -> Self {
        Self {
            channels,
            little_endian,
            dop: vec![0; period_frames * 2 * channels],
            filled: 0,
            stash: None,
        }
    }

    /// Fills `out` (`period_frames * channels * 4` bytes) and returns the DoP
    /// frames it carries. Pads with DSD silence on underrun or pause, skips
    /// chunks of a stale generation (seek). No allocation, lock or panic.
    pub(crate) fn fill(
        &mut self,
        out: &mut [u8],
        cons: &mut Cons,
        generation: &AtomicU64,
        paused: bool,
    ) -> u64 {
        let cur_gen = generation.load(Ordering::Relaxed);
        while !paused && self.filled < self.dop.len() {
            let Some((v, off)) = &mut self.stash else {
                match cons.try_pop() {
                    Some(c) if c.generation == cur_gen => {
                        if let ChunkData::I24Dop(v) = c.data {
                            self.stash = Some((v, 0));
                        }
                    }
                    Some(_) => {}
                    None => break,
                }
                continue;
            };
            let k = (v.len() - *off).min(self.dop.len() - self.filled);
            self.dop[self.filled..self.filled + k].copy_from_slice(&v[*off..*off + k]);
            *off += k;
            self.filled += k;
            if *off >= v.len() {
                self.stash = None;
            }
        }
        let used =
            crate::dsd_native::pack_dop(&self.dop[..self.filled], self.channels, out).unwrap_or(0);
        if self.little_endian {
            for w in out[..used * 2].as_chunks_mut::<4>().0 {
                w.reverse();
            }
        }
        out[used * 2..].fill(SILENCE);
        self.dop.copy_within(used..self.filled, 0);
        self.filled -= used;
        (used / self.channels.max(1)) as u64
    }
}

#[cfg(target_os = "linux")]
mod imp {
    use std::sync::Arc;
    use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};

    use alsa::pcm::{Access, Format, HwParams, PCM};
    use alsa::{Direction, ValueOr};

    use super::super::live::live_stream;
    use super::{Cons, DsdFeed, LiveStream, SILENCE, hw_pcm_id};
    use crate::decoder::OutputSpec;

    /// Output thread writing `DSD_U32` periods to the `hw:` device.
    pub(crate) struct NativeDsdStream {
        stop: Arc<AtomicBool>,
        join: Option<std::thread::JoinHandle<()>>,
        label: String,
    }

    impl NativeDsdStream {
        pub(crate) fn label(&self) -> &str {
            &self.label
        }
    }

    impl Drop for NativeDsdStream {
        fn drop(&mut self) {
            self.stop.store(true, Ordering::Relaxed);
            if let Some(j) = self.join.take() {
                let _ = j.join();
            }
        }
    }

    /// Opens `pcm_id`'s card in a DSD format at the track's rate, else gives
    /// back the ring with the reason.
    pub(crate) fn open(
        pcm_id: Option<&str>,
        spec: &OutputSpec,
        cons: Cons,
        paused: Arc<AtomicBool>,
        generation: Arc<AtomicU64>,
        frames_out: Arc<AtomicU64>,
    ) -> Result<(NativeDsdStream, LiveStream), (String, Cons)> {
        let (pcm, fmt, period, label) = match configure(pcm_id, spec) {
            Ok(c) => c,
            Err(e) => return Err((e, cons)),
        };
        let stop = Arc::new(AtomicBool::new(false));
        let stop_t = stop.clone();
        let channels = usize::from(spec.channels);
        let (live, mut slot) = live_stream(spec, true, cons);
        let dead = live.dead.clone();
        // setup, not the real-time path: same as the exclusive WASAPI worker
        let join = std::thread::Builder::new()
            .name("auris-alsa-dsd".into())
            .spawn(move || {
                let io = pcm.io_bytes();
                let frame_bytes = channels * 4;
                let mut out = vec![SILENCE; period * frame_bytes];
                let mut feed = DsdFeed::new(channels, period, fmt == Format::DSDU32LE);
                while !stop_t.load(Ordering::Relaxed) {
                    let played = feed.fill(
                        &mut out,
                        slot.ring(),
                        &generation,
                        paused.load(Ordering::Relaxed),
                    );
                    frames_out.fetch_add(played, Ordering::Relaxed);
                    let mut off = 0;
                    while off < out.len() {
                        match io.writei(&out[off..]) {
                            Ok(n) => off += n * frame_bytes,
                            Err(e) => {
                                if let Err(e) = pcm.try_recover(e, true) {
                                    tracing::error!("DSD natif: écriture ALSA: {e} — flux arrêté");
                                    dead.store(true, Ordering::Relaxed);
                                    return;
                                }
                            }
                        }
                    }
                }
                // ends on DSD silence: dropping the buffer cuts the sound (#815)
                out.fill(SILENCE);
                let _ = io.writei(&out);
                let _ = pcm.drain();
            })
            .expect("spawn thread DSD natif");
        let stream = NativeDsdStream {
            stop,
            join: Some(join),
            label,
        };
        Ok((stream, live))
    }

    /// `hw:` device in `DSD_U32_BE` (else `_LE`), interleaved, at DSD/32 Hz.
    fn configure(
        pcm_id: Option<&str>,
        spec: &OutputSpec,
    ) -> Result<(PCM, Format, usize, String), String> {
        let hw = pcm_id.and_then(hw_pcm_id).ok_or_else(|| {
            format!(
                "« {} » n'est pas une carte ALSA (hw:)",
                pcm_id.unwrap_or("?")
            )
        })?;
        // DoP carrier = DSD rate / 16; one DSD_U32 frame = 32 DSD bits
        let rate = spec.rate / 2;
        let err = |what: &str, e: alsa::Error| format!("{hw}: {what}: {e}");
        let pcm = PCM::new(&hw, Direction::Playback, false).map_err(|e| err("ouverture", e))?;
        let fmt = {
            let hwp = HwParams::any(&pcm).map_err(|e| err("paramètres", e))?;
            hwp.set_access(Access::RWInterleaved)
                .map_err(|e| err("accès entrelacé", e))?;
            hwp.set_channels(u32::from(spec.channels))
                .map_err(|e| err("canaux", e))?;
            let fmt = [Format::DSDU32BE, Format::DSDU32LE]
                .into_iter()
                .find(|f| hwp.test_format(*f).is_ok())
                .ok_or_else(|| format!("{hw}: ni DSD_U32_BE ni DSD_U32_LE exposé"))?;
            hwp.set_format(fmt).map_err(|e| err("format", e))?;
            let level = u64::from(spec.rate) * 16 / 44_100;
            hwp.set_rate(rate, ValueOr::Nearest)
                .map_err(|e| err(&format!("DSD{level} ({rate} Hz)"), e))?;
            let _ = hwp.set_buffer_time_near(200_000, ValueOr::Nearest);
            let _ = hwp.set_period_time_near(50_000, ValueOr::Nearest);
            pcm.hw_params(&hwp).map_err(|e| err("paramètres", e))?;
            fmt
        };
        let period = pcm
            .hw_params_current()
            .and_then(|h| h.get_period_size())
            .map_err(|e| err("période", e))?
            .max(1) as usize;
        Ok((pcm, fmt, period, format!("{hw} {fmt} {rate} Hz")))
    }
}

#[cfg(not(target_os = "linux"))]
mod imp {
    use std::sync::Arc;
    use std::sync::atomic::{AtomicBool, AtomicU64};

    use super::{Cons, LiveStream};
    use crate::decoder::OutputSpec;

    /// No native DSD off Linux (ASIO is out of scope, #756).
    pub(crate) enum NativeDsdStream {}

    impl NativeDsdStream {
        pub(crate) fn label(&self) -> &str {
            match *self {}
        }
    }

    pub(crate) fn open(
        _pcm_id: Option<&str>,
        _spec: &OutputSpec,
        cons: Cons,
        _paused: Arc<AtomicBool>,
        _generation: Arc<AtomicU64>,
        _frames_out: Arc<AtomicU64>,
    ) -> Result<(NativeDsdStream, LiveStream), (String, Cons)> {
        Err(("Linux seulement (ALSA)".into(), cons))
    }
}

pub(crate) use imp::{NativeDsdStream, open};

#[cfg(test)]
#[path = "alsa_dsd_tests.rs"]
mod tests;
