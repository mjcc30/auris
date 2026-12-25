//! #1080: the stretcher works in whole frames, so that a channel never lands on
//! another one and no chunk ends in the middle of a frame.

use super::*;

const RATE: usize = 44_100;
const RATIOS: [f64; 3] = [0.952, 0.98, 1.05];
/// Frames of an MP3 packet: what the decode worker pushes at a time.
const PACKET: usize = 1152;

fn sine(freq: f64, amp: f64, frames: usize) -> Vec<f32> {
    (0..frames)
        .map(|i| (amp * (std::f64::consts::TAU * freq * i as f64 / RATE as f64).sin()) as f32)
        .collect()
}

/// One tone and one level per channel.
fn tones(channels: usize, frames: usize) -> Vec<Vec<f32>> {
    (0..channels)
        .map(|c| sine(440.0 + 170.0 * c as f64, 0.8 - 0.1 * c as f64, frames))
        .collect()
}

fn interleave(channels: &[Vec<f32>]) -> Vec<f32> {
    (0..channels[0].len())
        .flat_map(|f| channels.iter().map(move |c| c[f]))
        .collect()
}

/// Feeds the stretcher as the decode worker does, then drains it. Returns the
/// chunks it gave.
fn stream(st: &mut WsolaStream, input: &[f32], channels: usize) -> Vec<Vec<f32>> {
    let mut chunks = Vec::new();
    for packet in input.chunks(PACKET * channels) {
        st.push(packet);
        chunks.push(st.pull(packet.len()));
    }
    st.finish();
    loop {
        let out = st.pull(PACKET * channels * 4);
        if out.is_empty() {
            break;
        }
        chunks.push(out);
    }
    chunks
}

/// The OLA of one channel, written apart: windows of 2048 samples, 1024 apart.
fn reference_mono(input: &[f32], ratio: f64) -> Vec<f32> {
    let mut padded = input.to_vec();
    padded.resize(input.len() + 4096, 0.0);
    let mut out = Vec::new();
    let (mut at, mut write) = (0, 0.0f64);
    while at + 2048 <= padded.len() {
        let base = write as usize;
        out.resize(base + 2048, 0.0);
        for i in 0..2048 {
            out[base + i] += padded[at + i] * hann(i, 2048);
        }
        write += 1024.0 * ratio;
        at += 1024;
    }
    out.truncate((input.len() as f64 * ratio) as usize);
    out
}

#[test]
fn mono_sounds_as_before_1080() {
    let input = sine(440.0, 0.8, RATE);
    for ratio in RATIOS {
        assert_eq!(
            wsola_stretch(&input, ratio, 1),
            reference_mono(&input, ratio),
            "ratio {ratio}"
        );
    }
}

#[test]
fn every_channel_is_stretched_as_if_it_were_alone_1080() {
    for channels in [2, 6] {
        let alone = tones(channels, RATE);
        let input = interleave(&alone);
        for ratio in RATIOS {
            let out = wsola_stretch(&input, ratio, channels);
            let expected: Vec<_> = alone.iter().map(|c| reference_mono(c, ratio)).collect();
            assert_eq!(
                out,
                interleave(&expected),
                "{channels} channels, ratio {ratio}"
            );
        }
    }
}

#[test]
fn every_chunk_holds_whole_frames_and_the_length_is_right_1080() {
    for channels in [2, 6] {
        let input = interleave(&tones(channels, RATE));
        for ratio in RATIOS {
            let chunks = stream(&mut WsolaStream::new(ratio, channels), &input, channels);
            for (i, c) in chunks.iter().enumerate() {
                assert_eq!(
                    c.len() % channels,
                    0,
                    "{channels} channels, ratio {ratio}: chunk {i} holds {} samples",
                    c.len()
                );
            }
            let frames = chunks.iter().map(Vec::len).sum::<usize>() / channels;
            assert_eq!(
                frames,
                (RATE as f64 * ratio) as usize,
                "{channels} channels, ratio {ratio}"
            );
        }
    }
}

/// A sample pulled before the next window was added to it loses that window.
#[test]
fn chunk_by_chunk_sounds_as_all_at_once_1080() {
    for channels in [1, 2] {
        let input = interleave(&tones(channels, RATE * 3));
        for ratio in RATIOS {
            let mut st = WsolaStream::new(ratio, channels);
            let streamed = stream(&mut st, &input, channels).concat();
            let whole = wsola_stretch(&input, ratio, channels);
            let lost = streamed.iter().zip(&whole).filter(|(a, b)| a != b).count();
            assert_eq!(
                lost, 0,
                "{channels} channels, ratio {ratio}: samples differ"
            );
        }
    }
}

#[test]
fn a_reset_drops_what_was_held_and_keeps_the_tempo_1080() {
    let before = interleave(&tones(2, RATE));
    for ratio in RATIOS {
        let mut st = WsolaStream::new(ratio, 2);
        for packet in before.chunks(PACKET * 2) {
            st.push(packet);
            st.pull(packet.len());
        }
        st.reset();
        assert!(st.pull(before.len()).is_empty(), "ratio {ratio}");
        let after = vec![-0.25f32; RATE * 2];
        let out = stream(&mut st, &after, 2).concat();
        assert_eq!(out, wsola_stretch(&after, ratio, 2), "ratio {ratio}");
    }
}
