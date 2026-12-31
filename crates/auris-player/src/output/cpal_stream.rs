//! cpal and exclusive WASAPI stream construction.

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicU8, AtomicU64, Ordering};

use auris_core::{AurisError, BrowserFrame, Result, RwLockExt};
use cpal::traits::{DeviceTrait, StreamTrait};
use cpal::{
    BufferSize, I24, SampleFormat, StreamConfig, SupportedBufferSize, SupportedStreamConfigRange,
};
use tokio::sync::broadcast;

#[cfg(target_os = "windows")]
use super::RenderParams;
use super::{AudioOutput, Cons, RenderState, compute_gain, live, render_samples};
use crate::decoder::OutputSpec;
use crate::eq::EqConfig;
use crate::karaoke::KaraokeCfg;

/// 50 ms period, so a 100 ms buffer (cpal uses two periods): the ALSA default
/// was 10 ms on a USB DAC, too short for a busy Raspberry Pi (#820).
fn alsa_period(rate: u32, supported: &SupportedBufferSize) -> BufferSize {
    match supported {
        SupportedBufferSize::Range { min, max } => {
            BufferSize::Fixed((rate / 20).min(*max).max(*min))
        }
        SupportedBufferSize::Unknown => BufferSize::Default,
    }
}

impl AudioOutput {
    /// Builds (and replaces) the output stream for a given spec.
    #[allow(clippy::too_many_arguments)]
    pub fn build_stream(
        &mut self,
        spec: &OutputSpec,
        mut cons: Cons,
        volume: Arc<AtomicU8>,
        muted: Arc<AtomicBool>,
        frames_out: Arc<AtomicU64>,
        generation: Arc<AtomicU64>,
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
        let was_paused = self.paused.swap(false, Ordering::Relaxed);
        if let Some(live) = &mut self.live {
            eq.write_or_recover()
                .prepare_for_stream(spec.rate, spec.channels as usize);
            match live.feed(spec, self.dsd_native, cons) {
                Ok(()) => return Ok(()),
                Err(back) => cons = back,
            }
        }
        self.live = None;
        if !was_paused {
            self.wait_fade_out();
        }
        self.stream = None; // stops the old stream
        // Also releases the old exclusive WASAPI stream: as long as it runs, it
        // holds the endpoint in EXCLUSIVE and the new Initialize would fail
        // (AUDCLNT_E_DEVICE_IN_USE). Drop -> Stop + join of the worker.
        self.exclusive_stream = None;
        self.depth = None;
        self.native_dsd = None;
        self.notice = None;
        self.stop_drain();
        // Pre-build the EQ biquad chain off the audio thread for this stream's
        // sample rate and channel count (#605).
        eq.write_or_recover()
            .prepare_for_stream(spec.rate, spec.channels as usize);
        if let Some(pipe) = self.pipe.clone() {
            // CamillaDSP delegation in pipe mode (#82): raw f32le PCM -> FIFO.
            return self.build_pipe_stream(
                spec, cons, volume, muted, frames_out, generation, max_volume, curve, vol_mode, eq,
                karaoke, &pipe,
            );
        }
        let Some(device) = self.device.as_ref() else {
            // No cpal device: "Play here" stream to the browser.
            return self.build_browser_stream(
                spec, cons, volume, muted, frames_out, generation, max_volume, curve, vol_mode,
                out_mode, browser_tx, eq, karaoke,
            );
        };

        let _access = crate::lock::lock(&super::DEVICE_ACCESS);
        // Native DSD (#756): raw DSD on the ALSA card, else DoP below (the
        // engine falls back to PCM if DoP cannot open either).
        if self.dsd_native && spec.is_dsd_dop {
            let pcm_id = device
                .description()
                .ok()
                .and_then(|d| d.driver().map(str::to_owned));
            match super::alsa_dsd::open(
                pcm_id.as_deref(),
                spec,
                cons,
                self.paused.clone(),
                generation.clone(),
                frames_out.clone(),
            ) {
                Ok((stream, live)) => {
                    self.live = live::KEEP_OPEN.then_some(live);
                    tracing::info!("sortie DSD native: {}", stream.label());
                    self.backend = "dsd-natif";
                    self.native_dsd = Some(stream);
                    return Ok(());
                }
                Err((e, cons2)) => {
                    cons = cons2;
                    tracing::warn!("DSD natif indisponible ({e}) — repli DoP");
                    self.notice = Some(format!("DSD natif indisponible ({e}) — repli DoP"));
                }
            }
        }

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
                generation: generation.clone(),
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
                    // A card that takes less than asked is not opened again for
                    // each track: it would give the same.
                    let (format, rate, channels) = stream.format();
                    let opened = format.mix(rate, channels).bits_per_sample as u8;
                    self.depth = Some(opened.max(spec.bits));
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
                    if let Some(mix) = crate::wasapi_dop::device_mix_format(Some(&self.device_name))
                    {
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
            buffer_size: if cfg!(target_os = "linux") {
                alsa_period(spec.rate, range.buffer_size())
            } else {
                BufferSize::Default
            },
        };
        let src_channels = spec.channels as usize;
        // The browser stream only carries f32 PCM (no DoP frames).
        let forward_browser = !spec.is_dsd_dop;

        let (live, slot) = live::live_stream(spec, self.dsd_native, cons);

        macro_rules! start {
            ($t:ty) => {{
                let volume = volume.clone();
                let muted = muted.clone();
                let frames_out = frames_out.clone();
                let generation = generation.clone();
                let max_volume = max_volume.clone();
                let curve = curve.clone();
                let vol_mode = vol_mode.clone();
                let out_mode = out_mode.clone();
                let browser_tx = browser_tx.clone();
                let eq = eq.clone();
                let karaoke = karaoke.clone();
                let mut slot = slot;
                let dead = live.dead.clone();
                // Persistent audio-thread state: partial chunk stash + cached DSP configs.
                let mut render_state = RenderState::for_dac(spec.rate, spec.is_dsd_dop);
                let rate = u64::from(spec.rate.max(1));
                let paused = self.paused.clone();
                let latency_us = self.latency_us.clone();
                let stream = device
                    .build_output_stream::<$t, _, _>(
                        stream_config.clone(),
                        move |data: &mut [$t], info| {
                            let ts = info.timestamp();
                            let queued = ts.playback.saturating_duration_since(ts.callback);
                            let frames = (data.len() / out_channels.max(1)) as u64;
                            latency_us.store(
                                queued.as_micros() as u64 + frames * 1_000_000 / rate,
                                Ordering::Relaxed,
                            );
                            render_state.paused = paused.load(Ordering::Relaxed);
                            let gain = compute_gain(
                                volume.load(Ordering::Relaxed),
                                max_volume.load(Ordering::Relaxed),
                                curve.load(Ordering::Relaxed),
                                vol_mode.load(Ordering::Relaxed),
                                muted.load(Ordering::Relaxed),
                            );
                            let _ = render_samples::<$t>(
                                data,
                                &mut render_state,
                                slot.ring(),
                                &generation,
                                src_channels,
                                out_channels,
                                &eq,
                                &karaoke,
                                gain,
                                forward_browser,
                                &out_mode,
                                &browser_tx,
                                &frames_out,
                            );
                        },
                        move |err| {
                            if err.kind() == cpal::ErrorKind::DeviceNotAvailable {
                                dead.store(true, Ordering::Relaxed);
                            }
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
                self.live = live::KEEP_OPEN.then_some(live);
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
                )));
            }
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_alsa_period_is_50_ms_within_the_limits_of_the_card_820() {
        let range = |min, max| SupportedBufferSize::Range { min, max };
        let period = |rate, r: &SupportedBufferSize| alsa_period(rate, r);
        assert_eq!(period(192_000, &range(6, 65_536)), BufferSize::Fixed(9_600));
        assert_eq!(period(44_100, &range(6, 65_536)), BufferSize::Fixed(2_205));
        assert_eq!(period(192_000, &range(6, 4_096)), BufferSize::Fixed(4_096));
        assert_eq!(
            period(8_000, &range(1_024, 4_096)),
            BufferSize::Fixed(1_024)
        );
        let unknown = SupportedBufferSize::Unknown;
        assert_eq!(period(44_100, &unknown), BufferSize::Default);
    }
}
