//! Per-sample karaoke + EQ chain shared by the DAC callback (cpal and exclusive
//! WASAPI), "Play here" and the CamillaDSP pipe (#618).

use crate::eq::{EqConfig, EqProcessor};
use crate::karaoke::{KaraokeCfg, karaoke_pair};

/// Karaoke then parametric EQ for source channel `ch` of frame `frame` of the
/// interleaved buffer `v`. The volume gain is left to the caller. Real-time
/// safe once the EQ chain is built.
#[allow(clippy::too_many_arguments)]
#[inline]
pub(crate) fn dsp_sample(
    v: &[f32],
    frame: usize,
    src_channels: usize,
    ch: usize,
    karaoke: KaraokeCfg,
    eq: &EqConfig,
    eq_proc: &mut EqProcessor,
    rate: u32,
) -> f32 {
    // Karaoke (#119) attenuates the stereo mid (centered vocals) before the EQ;
    // bit-exact bypass if disabled, mono or beyond the front pair.
    let s = if karaoke.enabled && src_channels >= 2 && ch < 2 {
        let (l, r) = karaoke_pair(v, frame, src_channels, karaoke);
        if ch == 0 { l } else { r }
    } else {
        v[frame * src_channels + ch]
    };
    eq_proc.process(eq, rate, src_channels, ch, s)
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

    fn eq_cfg(enabled: bool) -> EqConfig {
        EqConfig {
            enabled,
            bands: vec![
                EqBandParams {
                    freq_hz: 100,
                    gain_db: 6.0,
                },
                EqBandParams {
                    freq_hz: 3000,
                    gain_db: -4.5,
                },
            ],
            version: 1,
        }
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

    /// Frozen reference of the chain as it was before the extraction.
    /// `order` = source channel processed for each produced sample of a frame.
    fn reference(src: &[f32], channels: usize, order: &[usize], k: bool, e: bool) -> Vec<u32> {
        let mut chain = EqChain::new(&eq_cfg(true).bands, RATE, channels);
        let mut out = Vec::new();
        for frame in src.chunks(channels) {
            for &c in order {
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
            &RwLock::new(eq_cfg(e)),
            RATE,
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
            Arc::new(RwLock::new(eq_cfg(e))),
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
                    let order: Vec<usize> = (0..channels).collect();
                    let expected = reference(&src, channels, &order, k, e);
                    assert_eq!(
                        bits(&render_browser(channels, k, e)),
                        expected,
                        "browser {case}"
                    );
                    assert_eq!(bits(&render_pipe(channels, k, e)), expected, "pipe {case}");
                    for out_channels in [1, 2, 6] {
                        // The DAC path runs the chain once per OUTPUT channel.
                        let order: Vec<usize> =
                            (0..out_channels).map(|o| o.min(channels - 1)).collect();
                        assert_eq!(
                            bits(&render_dac(channels, out_channels, k, e)),
                            reference(&src, channels, &order, k, e),
                            "dac out={out_channels} {case}"
                        );
                    }
                }
            }
        }
    }

    /// The copies are NOT equivalent: with a mono source on a stereo DAC the EQ
    /// state advances twice per frame, so the DAC differs from "Play here".
    #[test]
    fn mono_on_stereo_dac_differs_from_play_here_with_eq() {
        let dac = render_dac(1, 2, false, true);
        let browser = render_browser(1, false, true);
        let left: Vec<f32> = dac.iter().step_by(2).copied().collect();
        let right: Vec<f32> = dac.iter().skip(1).step_by(2).copied().collect();
        let max_diff = |a: &[f32], b: &[f32]| {
            a.iter()
                .zip(b)
                .fold(0.0f32, |m, (x, y)| m.max((x - y).abs()))
        };
        println!(
            "mono/stereo EQ: max |dac L - browser| = {}, max |dac L - dac R| = {}",
            max_diff(&left, &browser),
            max_diff(&left, &right)
        );
        assert_ne!(bits(&left), bits(&browser));
        assert_ne!(bits(&left), bits(&right));
    }
}
