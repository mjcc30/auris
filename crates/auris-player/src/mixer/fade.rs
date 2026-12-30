//! Crossfade under way: the end of track A over the start of track B.

use std::f64::consts::FRAC_PI_2;
use std::sync::Arc;
use std::sync::atomic::AtomicBool;

use super::Handover;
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
    /// Says that the decoder of A ended, and tells the engine where B starts.
    pub(super) handover: Option<Arc<Handover>>,
    /// Samples of A taken from its ring and not mixed yet: the chunks of the
    /// two tracks have different sizes (#1084).
    pub(super) a: Vec<f32>,
    /// Chunk of B about to be mixed.
    pub(super) b: Option<Vec<f32>>,
}

impl Xf {
    pub(super) fn a_ended(&self) -> bool {
        self.handover.as_ref().is_some_and(|h| h.current_ended())
    }

    /// B is being mixed, and the engine was told.
    pub(super) fn started(&self) -> bool {
        self.handover
            .as_ref()
            .is_some_and(|h| h.taken_at().is_some())
    }

    /// B is ready, after `at` frames of A. False = the engine gave B up. A fade
    /// that starts late is shorter: it ends with A, not after it.
    pub(super) fn start(&mut self, at: u64) -> bool {
        let Some(handover) = self.handover.as_ref().filter(|_| !self.started()) else {
            return true;
        };
        let late = at.saturating_sub(self.start_at) as usize;
        self.xf_frames = self.xf_frames.saturating_sub(late).max(1);
        handover.take(at)
    }

    /// Samples of A still missing to mix the chunk of B.
    pub(super) fn wants_a(&self) -> bool {
        self.b.as_ref().is_some_and(|b| self.a.len() < b.len())
    }

    /// Mixes the chunk of B with as much of A, with the equal-power curve. If A
    /// has less left, it is over: B goes to full power.
    pub(super) fn mix(&mut self) -> Vec<f32> {
        let mut out = self.b.take().unwrap_or_default();
        for (i, frame) in out.chunks_mut(self.channels).enumerate() {
            let t = (self.done as f64 / self.xf_frames as f64).min(1.0);
            let wa = (t * FRAC_PI_2).cos() as f32;
            let wb = (t * FRAC_PI_2).sin() as f32;
            let a = self.a.get(i * self.channels..).unwrap_or_default();
            for (b, a) in frame.iter_mut().zip(a) {
                *b = a * wa + *b * wb;
            }
            self.done += 1;
        }
        self.a.drain(..out.len().min(self.a.len()));
        out
    }
}
