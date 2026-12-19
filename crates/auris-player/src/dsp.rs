//! Per-sample karaoke + EQ chain shared by the DAC callback (cpal and exclusive
//! WASAPI), "Play here" and the CamillaDSP pipe (#618).

use crate::eq::EqProcessor;
use crate::karaoke::{KaraokeCfg, karaoke_pair};

/// Karaoke then parametric EQ for source channel `ch` of frame `frame` of the
/// interleaved buffer `v`. The volume gain is left to the caller. Real-time
/// safe: the EQ chain is pre-built off-thread (#605).
#[inline]
pub(crate) fn dsp_sample(
    v: &[f32],
    frame: usize,
    src_channels: usize,
    ch: usize,
    karaoke: KaraokeCfg,
    eq_proc: &mut EqProcessor,
) -> f32 {
    // Karaoke (#119) attenuates the stereo mid (centered vocals) before the EQ;
    // bit-exact bypass if disabled, mono or beyond the front pair.
    let s = if karaoke.enabled && src_channels >= 2 && ch < 2 {
        let (l, r) = karaoke_pair(v, frame, src_channels, karaoke);
        if ch == 0 { l } else { r }
    } else {
        v[frame * src_channels + ch]
    };
    eq_proc.process(ch, s)
}

#[cfg(test)]
mod tests {
    use std::sync::atomic::{AtomicBool, AtomicU8, AtomicU64};
    use std::sync::{Arc, RwLock};

    use auris_core::BrowserFrame;
    use ringbuf::traits::Producer;
    use tokio::sync::broadcast;

    use crate::decoder::{Chunk, ChunkData, OutputSpec};
    use crate::eq::{EqBandParams, EqChain, EqConfig};
    use crate::karaoke::{KaraokeCfg, reduce_vocals};
    use crate::output::{AudioOutput, RenderState, make_ring, render_samples};

    const RATE: u32 = 44100;
    const FRAMES: usize = 256;
    // Software volume 80 %, linear curve.
    const GAIN: f32 = 0.8;

    fn eq_bands() -> Vec<EqBandParams> {
        vec![
            EqBandParams {
                freq_hz: 100,
                gain_db: 6.0,
            },
            EqBandParams {
                freq_hz: 3000,
                gain_db: -4.5,
            },
        ]
    }

    fn eq_cfg(enabled: bool, channels: usize) -> EqConfig {
        EqConfig::for_stream(enabled, eq_bands(), RATE, channels)
    }

    fn karaoke_cfg(enabled: bool) -> KaraokeCfg {
        KaraokeCfg {
            enabled,
            intensity: 70,
        }
    }

    fn source(channels: usize) -> Vec<f32> {
        (0..FRAMES * channels)
            .map(|i| ((i * 37 % 101) as f32 / 101.0) - 0.5)
            .collect()
    }

    /// Reference of the chain since #814: karaoke + EQ run once per SOURCE
    /// channel and per frame, as "Play here" and the CamillaDSP pipe do.
    fn reference(src: &[f32], channels: usize, k: bool, e: bool) -> Vec<u32> {
        let mut chain = EqChain::new(&eq_bands(), RATE, channels);
        let mut out = Vec::new();
        for frame in src.chunks(channels) {
            for c in 0..channels {
                let mut s = frame[c];
                if k && channels >= 2 && c < 2 {
                    let (l, r) = reduce_vocals(frame[0], frame[1], 70);
                    s = if c == 0 { l } else { r };
                }
                if e {
                    s = chain.process_sample(c, s);
                }
                out.push((s * GAIN).to_bits());
            }
        }
        out
    }

    /// Maps per-source-channel reference samples to a DAC output layout:
    /// output channel `oc` carries source channel `oc.min(channels - 1)`.
    fn dac_layout(reference: &[u32], channels: usize, out_channels: usize) -> Vec<u32> {
        let mut out = Vec::with_capacity(reference.len() / channels * out_channels);
        for frame in reference.chunks(channels) {
            for oc in 0..out_channels {
                out.push(frame[oc.min(channels - 1)]);
            }
        }
        out
    }

    fn bits(samples: &[f32]) -> Vec<u32> {
        samples.iter().map(|s| s.to_bits()).collect()
    }

    /// DAC path: `render_samples` is the body of both the cpal callback and the
    /// exclusive WASAPI worker.
    fn render_dac(channels: usize, out_channels: usize, k: bool, e: bool) -> Vec<f32> {
        let (mut prod, mut cons) = make_ring(2);
        prod.try_push(Chunk {
            generation: 1,
            data: ChunkData::F32(source(channels)),
        })
        .unwrap();
        let mut data = vec![0.0f32; FRAMES * out_channels];
        let mut state = RenderState::new();
        let (tx, _rx) = broadcast::channel(1);
        render_samples::<f32>(
            &mut data,
            &mut state,
            &mut cons,
            &AtomicU64::new(1),
            channels,
            out_channels,
            &RwLock::new(eq_cfg(e, channels)),
            &RwLock::new(karaoke_cfg(k)),
            GAIN,
            false,
            &AtomicU8::new(0),
            &tx,
            &AtomicU64::new(0),
        );
        data
    }

    fn start(
        out: &mut AudioOutput,
        channels: usize,
        k: bool,
        e: bool,
    ) -> broadcast::Receiver<BrowserFrame> {
        let (mut prod, cons) = make_ring(2);
        prod.try_push(Chunk {
            generation: 1,
            data: ChunkData::F32(source(channels)),
        })
        .unwrap();
        let (tx, rx) = broadcast::channel(4);
        let spec = OutputSpec {
            rate: RATE,
            channels: channels as u8,
            bits: 16,
            is_dsd_dop: false,
        };
        out.build_stream(
            &spec,
            cons,
            Arc::new(AtomicU8::new(80)),
            Arc::new(AtomicBool::new(false)),
            Arc::new(AtomicU64::new(0)),
            Arc::new(AtomicU64::new(1)),
            Arc::new(AtomicU8::new(100)),
            Arc::new(AtomicU8::new(1)),
            Arc::new(AtomicU8::new(0)),
            Arc::new(AtomicU8::new(1)),
            tx,
            Arc::new(RwLock::new(eq_cfg(e, channels))),
            Arc::new(RwLock::new(karaoke_cfg(k))),
        )
        .unwrap();
        rx
    }

    fn render_browser(channels: usize, k: bool, e: bool) -> Vec<f32> {
        let mut out = AudioOutput::browser_only("test");
        let mut rx = start(&mut out, channels, k, e);
        let frame = rx.blocking_recv();
        out.stop();
        match frame {
            Ok(BrowserFrame::Pcm(samples)) => samples.to_vec(),
            other => panic!("unexpected frame: {other:?}"),
        }
    }

    fn render_pipe(channels: usize, k: bool, e: bool) -> Vec<f32> {
        // A regular file stands in for the FIFO.
        let path = std::env::temp_dir().join(format!(
            "auris-dsp-{}-{channels}{k}{e}.pcm",
            std::process::id()
        ));
        std::fs::write(&path, []).unwrap();
        let mut out = AudioOutput::pipe(path.to_str().unwrap());
        start(&mut out, channels, k, e);
        let want = FRAMES * channels * 4;
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(5);
        let mut bytes = Vec::new();
        while bytes.len() < want && std::time::Instant::now() < deadline {
            std::thread::sleep(std::time::Duration::from_millis(5));
            bytes = std::fs::read(&path).unwrap();
        }
        out.stop();
        std::fs::remove_file(&path).unwrap();
        bytes
            .as_chunks::<4>()
            .0
            .iter()
            .map(|b| f32::from_le_bytes(*b))
            .collect()
    }

    #[test]
    fn every_path_keeps_its_output_sample_for_sample() {
        for channels in [1, 2, 6] {
            for k in [false, true] {
                for e in [false, true] {
                    let src = source(channels);
                    let case = format!("channels={channels} karaoke={k} eq={e}");
                    let expected = reference(&src, channels, k, e);
                    assert_eq!(
                        bits(&render_browser(channels, k, e)),
                        expected,
                        "browser {case}"
                    );
                    assert_eq!(bits(&render_pipe(channels, k, e)), expected, "pipe {case}");
                    for out_channels in [1, 2, 6] {
                        // #814: the DAC path runs the chain once per SOURCE
                        // channel, then copies each filtered sample to the
                        // output channels that map to it.
                        assert_eq!(
                            bits(&render_dac(channels, out_channels, k, e)),
                            dac_layout(&expected, channels, out_channels),
                            "dac out={out_channels} {case}"
                        );
                    }
                }
            }
        }
    }

    /// #814: with a mono source on a stereo DAC the EQ state must advance once
    /// per source frame, so both output channels carry exactly the "Play here"
    /// samples. Before the fix the chain ran once per OUTPUT channel: the
    /// state advanced twice per frame and L != R (measured on an isolated
    /// release instance: max |L - R| = 0.0049 with +12 dB @ 1 kHz on a mono
    /// 1 kHz tone, the capture matching the per-output-channel model
    /// bit-exactly).
    #[test]
    fn mono_on_stereo_dac_matches_play_here_with_eq_814() {
        let dac = render_dac(1, 2, false, true);
        let browser = render_browser(1, false, true);
        let left: Vec<f32> = dac.iter().step_by(2).copied().collect();
        let right: Vec<f32> = dac.iter().skip(1).step_by(2).copied().collect();
        assert_eq!(bits(&left), bits(&browser), "dac L != play here");
        assert_eq!(bits(&right), bits(&browser), "dac R != play here");
        assert_eq!(bits(&left), bits(&right), "dac L != dac R");
    }
}
