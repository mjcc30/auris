//! Anti-stall playback watchdog.

use std::time::{Duration, Instant};

const STALL_TIMEOUT: Duration = Duration::from_secs(15);

/// Tracks whether output frames advance while playing a non-live track.
pub(crate) struct StallWatchdog {
    last_frames: u64,
    last_frames_at: Instant,
    warned: bool,
}

impl StallWatchdog {
    pub(crate) fn new(now: Instant) -> Self {
        Self {
            last_frames: 0,
            last_frames_at: now,
            warned: false,
        }
    }

    /// Returns `true` once per stall when a playing, non-live track emits no
    /// output frames for more than 15 seconds.
    pub(crate) fn poll_at(
        &mut self,
        playing: bool,
        is_live: bool,
        frames: u64,
        now: Instant,
    ) -> bool {
        if playing && !is_live {
            if frames != self.last_frames {
                self.last_frames = frames;
                self.last_frames_at = now;
                self.warned = false;
            } else if !self.warned && now.duration_since(self.last_frames_at) > STALL_TIMEOUT {
                self.warned = true;
                return true;
            }
        } else {
            self.last_frames = frames;
            self.last_frames_at = now;
            self.warned = false;
        }
        false
    }
}
