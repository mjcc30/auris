//! Crossfade under way: the end of track A over the start of track B.

use std::f64::consts::FRAC_PI_2;
use std::sync::Arc;
use std::sync::atomic::AtomicBool;

use crate::output::Cons;

pub(super) struct Xf {
    pub(super) cons_b: Cons,
    pub(super) xf_frames: usize,
    pub(super) channels: usize,
    pub(super) done: usize,
    pub(super) gen_a: u64,
    pub(super) gen_b: u64,
    /// Position (frames pushed) from which the fade starts.
    pub(super) start_at: u64,
    /// The decoder of B pushed its last frame.
    pub(super) b_ended: Arc<AtomicBool>,
}

impl Xf {
    /// Mixes a whole chunk of B with what is left of a chunk of A, with the
    /// equal-power curve.
    pub(super) fn mix(&mut self, stash_a: &mut Option<(Vec<f32>, usize)>, bv: &[f32]) -> Vec<f32> {
        let mut out = Vec::with_capacity(bv.len());
        for (i, &b) in bv.iter().enumerate() {
            let t = (self.done as f64 / self.xf_frames as f64).min(1.0);
            let wa = (t * FRAC_PI_2).cos() as f32;
            let wb = (t * FRAC_PI_2).sin() as f32;
            let a = match stash_a.as_mut() {
                Some((av, ao)) if *ao < av.len() => {
                    let v = av[*ao];
                    *ao += 1;
                    Some(v)
                }
                _ => None,
            };
            // if A runs out mid-fade, B goes to full power
            out.push(match a {
                Some(av) => av * wa + b * wb,
                None => b,
            });
            if (i + 1) % self.channels == 0 {
                self.done += 1;
            }
        }
        // stash_a fully consumed -> we set it back to None so that the
        // next round re-pops one from source A (otherwise A would
        // only contribute on its first chunk).
        if matches!(stash_a, Some((av, ao)) if *ao >= av.len()) {
            *stash_a = None;
        }
        out
    }
}
