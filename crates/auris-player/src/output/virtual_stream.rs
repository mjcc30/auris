//! Virtual audio output streams: "Play here" browser PCM forwarder and
//! CamillaDSP raw f32le FIFO pipe.

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicU8, AtomicU64, Ordering};
use std::time::{Duration, Instant};

use auris_core::{AurisError, BrowserFrame, Result};
use ringbuf::traits::Consumer;
use tokio::sync::broadcast;

use super::{AudioOutput, Cons, RenderState, compute_gain};
use crate::decoder::{ChunkData, OutputSpec};
use crate::dsp::dsp_sample;
use crate::eq::EqConfig;
use crate::karaoke::KaraokeCfg;

/// Longest lateness the browser stream catches up (busy machine). Beyond it,
/// nothing was playing (pause, slow source): the sound goes on in real time,
/// else the browser gets all the missed time at once (#1072).
const MAX_CATCH_UP: Duration = Duration::from_millis(250);

/// Real-time pace of the browser stream.
struct SendClock {
    start: Instant,
    sent: u64,
    rate: u32,
}

impl SendClock {
    fn new(rate: u32, now: Instant) -> Self {
        Self {
            start: now,
            sent: 0,
            rate,
        }
    }

    /// When the sound sent so far ends.
    fn end(&self) -> Instant {
        self.start + Duration::from_secs_f64(self.sent as f64 / f64::from(self.rate))
    }

    /// Counts `frames` sent at `now`; returns the time to wait before the next ones.
    fn sent(&mut self, frames: u64, now: Instant) -> Duration {
        let late = now.saturating_duration_since(self.end());
        if late > MAX_CATCH_UP {
            self.start += late;
        }
        self.sent += frames;
        self.end().saturating_duration_since(now)
    }
}

impl AudioOutput {
    /// "Browser only" stream: a thread drains the ring at real-time rate,
    /// applies EQ + gain, and forwards the f32 PCM to the browser.
    /// The thread is paced on the real clock so as not to flood the
    /// browser's buffer.
    #[allow(clippy::too_many_arguments)]
    pub(super) fn build_browser_stream(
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
                let mut clock = SendClock::new(rate, Instant::now());
                let mut render_state = RenderState::new();
                loop {
                    if stop2.load(Ordering::Relaxed) {
                        break;
                    }
                    if paused.load(Ordering::Relaxed) {
                        std::thread::sleep(std::time::Duration::from_millis(10));
                        continue;
                    }
                    match cons.try_pop() {
                        Some(chunk) if chunk.generation == generation.load(Ordering::Relaxed) => {
                            let frames = match &chunk.data {
                                ChunkData::F32(v) => (v.len() / src_channels.max(1)) as u64,
                                ChunkData::I24Dop(v) => (v.len() / src_channels.max(1)) as u64,
                            };
                            frames_out.fetch_add(frames, Ordering::Relaxed);
                            if forward_pcm && let ChunkData::F32(v) = chunk.data {
                                render_state.refresh_dsp(&eq, &karaoke);
                                let (k_cfg, eq_proc, browser_pool) = render_state.dsp_and_pool();
                                let gain = compute_gain(
                                    volume.load(Ordering::Relaxed),
                                    max_volume.load(Ordering::Relaxed),
                                    curve.load(Ordering::Relaxed),
                                    vol_mode.load(Ordering::Relaxed),
                                    muted.load(Ordering::Relaxed),
                                );
                                let sample_count = frames as usize * src_channels;
                                browser_pool.send(&browser_tx, sample_count, |dst| {
                                    let mut idx = 0;
                                    for f in 0..frames as usize {
                                        for c in 0..src_channels {
                                            let s =
                                                dsp_sample(&v, f, src_channels, c, k_cfg, eq_proc);
                                            dst[idx] = s * gain;
                                            idx += 1;
                                        }
                                    }
                                });
                            }
                            // ChunkData::I24Dop: consumed without forwarding.
                            std::thread::sleep(clock.sent(frames, Instant::now()));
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
    pub(super) fn build_pipe_stream(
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
                tracing::info!(
                    "pipe CamillaDSP {} ouvert (PCM f32le {} Hz)",
                    pipe.display(),
                    rate
                );
                let mut render_state = RenderState::new();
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
                        Some(chunk) if chunk.generation == generation.load(Ordering::Relaxed) => {
                            let frames = (match &chunk.data {
                                ChunkData::F32(v) => v.len(),
                                ChunkData::I24Dop(v) => v.len(),
                            } / src_channels.max(1)) as u64;
                            frames_out.fetch_add(frames, Ordering::Relaxed);
                            match chunk.data {
                                ChunkData::F32(v) => {
                                    render_state.refresh_dsp(&eq, &karaoke);
                                    let (k_cfg, eq_proc) = render_state.dsp();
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
                                        for c in 0..src_channels {
                                            let s = dsp_sample(
                                                &v,
                                                f,
                                                src_channels,
                                                c,
                                                k_cfg,
                                                eq_proc,
                                            );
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
}

#[cfg(test)]
#[path = "browser_pace_tests.rs"]
mod browser_pace_tests;

#[cfg(test)]
mod tests {
    use super::super::{AudioOutput, make_ring};
    use crate::decoder::{Chunk, ChunkData, OutputSpec};
    use crate::eq::EqConfig;
    use auris_core::BrowserFrame;
    use ringbuf::traits::Producer;
    use std::sync::Arc;
    use std::sync::atomic::{AtomicBool, AtomicU8, AtomicU64, Ordering};
    use tokio::sync::broadcast;

    #[test]
    fn browser_only_forward_pcm_sans_peripherique() {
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
        let generation = Arc::new(AtomicU64::new(7));
        let eq = Arc::new(std::sync::RwLock::new(EqConfig::default()));
        out.build_stream(
            &spec,
            cons,
            Arc::new(AtomicU8::new(100)),
            Arc::new(AtomicBool::new(false)),
            frames_out.clone(),
            generation.clone(),
            Arc::new(AtomicU8::new(100)),
            Arc::new(AtomicU8::new(0)),
            Arc::new(AtomicU8::new(0)),
            Arc::new(AtomicU8::new(1)),
            browser_tx,
            eq,
            Arc::new(std::sync::RwLock::new(crate::karaoke::KaraokeCfg::default())),
        )
        .unwrap();
        // 4 stereo frames, current generation
        prod.try_push(Chunk {
            generation: 7,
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
            generation: 6,
            data: ChunkData::F32(vec![9.0; 4]),
        })
        .unwrap();
        prod.try_push(Chunk {
            generation: 7,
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
            Arc::new(std::sync::RwLock::new(EqConfig::default())),
            Arc::new(std::sync::RwLock::new(crate::karaoke::KaraokeCfg::default())),
        )
        .unwrap();
        prod.try_push(Chunk {
            generation: 1,
            data: ChunkData::I24Dop(vec![0x1234; 8]),
        })
        .unwrap();
        // no PCM frame must come out for DoP
        assert!(browser_rx.try_recv().is_err());
        out.stop();
    }
}
