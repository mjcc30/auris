//! Change of track, shared by the engine, which prepares the next track, and
//! the mixer, which starts it: at the frame that follows the last one of the
//! current track (gapless, #1074), or with the fade (#1078).

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};

const WAITING: u64 = u64::MAX;
const CANCELLED: u64 = u64::MAX - 1;

/// Either the mixer takes the next track or the engine cancels it, never both.
pub struct Handover {
    /// Frame of the current track where the next one starts, once taken.
    at: AtomicU64,
    /// The decoder of the current track pushed its last frame.
    current_ended: Arc<AtomicBool>,
}

impl Handover {
    pub(crate) fn new(current_ended: Arc<AtomicBool>) -> Arc<Self> {
        Arc::new(Self {
            at: AtomicU64::new(WAITING),
            current_ended,
        })
    }

    pub(super) fn current_ended(&self) -> bool {
        self.current_ended.load(Ordering::SeqCst)
    }

    fn settle(&self, value: u64) -> bool {
        self.at
            .compare_exchange(WAITING, value, Ordering::SeqCst, Ordering::SeqCst)
            .is_ok()
    }

    /// Mixer: the next track starts after `at` frames. False = cancelled.
    pub(super) fn take(&self, at: u64) -> bool {
        self.settle(at)
    }

    /// Engine: false = too late, the mixer already sends the next track.
    pub(crate) fn cancel(&self) -> bool {
        self.settle(CANCELLED)
    }

    /// Frame where the next track starts, once the mixer sends it.
    pub(crate) fn taken_at(&self) -> Option<u64> {
        Some(self.at.load(Ordering::SeqCst)).filter(|&at| at < CANCELLED)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_handover_is_taken_or_cancelled_never_both_1074() {
        let taken = Handover::new(Arc::default());
        assert_eq!(taken.taken_at(), None);
        assert!(taken.take(42));
        assert!(!taken.cancel());
        assert_eq!(taken.taken_at(), Some(42));

        let cancelled = Handover::new(Arc::default());
        assert!(cancelled.cancel());
        assert!(!cancelled.take(42));
        assert_eq!(cancelled.taken_at(), None);
    }
}
