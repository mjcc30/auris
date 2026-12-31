//! The sound of a crossfade, compared with its curve sample by sample.

use std::f64::consts::FRAC_PI_2;

use super::*;
use crate::output::make_ring;

const START: usize = 500;
const FADE: usize = 20_000;

/// Sample of the track `t` (0 = the one that ends): its level says which frame
/// and which channel it is.
fn sample(t: usize, frame: usize, channel: usize) -> f32 {
    let level = 0.1 + 0.8 * (frame % 997) as f32 / 997.0;
    if t == channel { level } else { -level }
}

/// Frames `from..to` of a track, in chunks of these sizes, over and over.
fn fill(ring: &mut Prod, t: usize, from: usize, to: usize, sizes: &[usize]) {
    let (mut at, mut sizes) = (from, sizes.iter().cycle());
    while at < to {
        let end = (at + sizes.next().unwrap()).min(to);
        let data = (at..end).flat_map(|f| [sample(t, f, 0), sample(t, f, 1)]);
        let chunk = Chunk {
            generation: 1,
            data: ChunkData::F32(data.collect()),
        };
        assert!(ring.try_push(chunk).is_ok(), "ring too small");
        at = end;
    }
}

/// Everything the mixer sends when the first track, `first` frames long, fades
/// to the next one, `next` frames long.
fn faded(first: usize, next: usize, sizes_a: &[usize], sizes_b: &[usize]) -> Vec<f32> {
    let frames_out = Arc::new(AtomicU64::new(0));
    let (handle, mut out) = spawn_mixer(Arc::new(AtomicU64::new(1)), 1024, frames_out.clone());
    let (mut a, cons) = make_ring(1024);
    let (mut b, cons_b) = make_ring(1024);
    fill(&mut a, 0, 0, START, &[START]);
    fill(&mut a, 0, START, first, sizes_a);
    fill(&mut b, 1, 0, next, sizes_b);
    drop((a, b)); // decoded to the end
    // this rate lets one chunk go ahead of the listener: the fade always finds
    // the first track at its start
    handle.send(MixerCmd::SetSource {
        cons,
        channels: 2,
        rate: 1,
    });
    handle.send(MixerCmd::StartCrossfade {
        cons_b,
        xf_frames: FADE,
        channels: 2,
        gen_a: 1,
        gen_b: 1,
        start_at: START as u64,
        b_ended: Arc::default(),
    });
    frames_out.store(u64::MAX, Ordering::SeqCst);
    let mut heard = Vec::new();
    let deadline = std::time::Instant::now() + Duration::from_secs(10);
    while heard.len() < (START + next) * 2 {
        match out.try_pop() {
            Some(Chunk {
                data: ChunkData::F32(v),
                ..
            }) => heard.extend(v),
            _ => {
                assert!(std::time::Instant::now() < deadline, "{}", heard.len());
                std::thread::sleep(Duration::from_millis(1));
            }
        }
    }
    handle.stop();
    heard
}

/// Levels of the two tracks at the frame `f` of the fade.
fn curve(f: usize) -> (f32, f32) {
    let angle = (f as f64 / FADE as f64).min(1.0) * FRAC_PI_2;
    (angle.cos() as f32, angle.sin() as f32)
}

const SIZES: [(&[usize], &[usize]); 4] = [
    (&[1152], &[4096]),
    (&[4096], &[1152]),
    (&[1152, 576, 4608, 1, 300], &[4096, 1000, 2048, 7]),
    (&[2048], &[2048]),
];

/// The rest of a chunk came out at full level once the chunk of the other track
/// was used up.
#[test]
fn the_level_follows_the_curve_whatever_the_chunks_1084() {
    for (sizes_a, sizes_b) in SIZES {
        let heard = faded(START + FADE, FADE + 5_000, sizes_a, sizes_b);
        for (i, &s) in heard.iter().enumerate() {
            let (frame, ch) = (i / 2, i % 2);
            let want = match frame.checked_sub(START) {
                None => sample(0, frame, ch),
                Some(f) if f >= FADE => sample(1, f, ch),
                Some(f) => {
                    let (wa, wb) = curve(f);
                    sample(0, frame, ch) * wa + sample(1, f, ch) * wb
                }
            };
            assert!(
                (s - want).abs() < 1e-5,
                "{sizes_a:?} to {sizes_b:?}, frame {frame}: {s} for {want}"
            );
        }
    }
}

/// The next track is alone, at full level, from the frame that follows the last
/// one of the first track, and not before.
#[test]
fn a_track_that_ends_during_the_fade_is_heard_to_its_last_frame_1084() {
    let left = 7_001;
    for (sizes_a, sizes_b) in SIZES {
        let heard = faded(START + left, FADE, sizes_a, sizes_b);
        for (i, &s) in heard.iter().enumerate().skip(START * 2) {
            let (f, ch) = (i / 2 - START, i % 2);
            let (wa, wb) = curve(f);
            let want = if f < left {
                sample(0, START + f, ch) * wa + sample(1, f, ch) * wb
            } else {
                sample(1, f, ch)
            };
            assert!(
                (s - want).abs() < 1e-5,
                "{sizes_a:?} to {sizes_b:?}, frame {f} of the fade: {s} for {want}"
            );
        }
    }
}
