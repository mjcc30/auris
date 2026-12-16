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

#[cfg(test)]
mod tests {
    use super::*;
    use crate::decoder::{Chunk, ChunkData};
    use crate::eq::{EqConfig, EqProcessor};
    use crate::karaoke::KaraokeCfg;
    use crate::output::{Stash, make_ring, render_samples};
    use auris_core::BrowserFrame;
    use ringbuf::traits::Producer;
    use std::sync::RwLock;
    use std::sync::atomic::{AtomicU8, AtomicU64, Ordering};
    use tokio::sync::broadcast;

    #[test]
    fn check_playback_stall_previent_apres_15s_source_muette_607() {
        let (mut prod, mut cons) = make_ring(4);
        let mut stash: Option<Stash> = None;
        let generation = AtomicU64::new(1);
        let eq = RwLock::new(EqConfig::default());
        let mut eq_proc = EqProcessor::new();
        let karaoke = RwLock::new(KaraokeCfg::default());
        let out_mode = AtomicU8::new(0);
        let (browser_tx, _rx) = broadcast::channel::<BrowserFrame>(4);
        let frames_out = AtomicU64::new(0);
        let mut buf = vec![0.0f32; 8];

        let t0 = Instant::now();
        let mut watchdog = StallWatchdog::new(t0);

        // Underrun at t0 + 15s (boundary: not > 15s yet)
        let _ = render_samples(
            &mut buf,
            &mut stash,
            &mut cons,
            &generation,
            2,
            2,
            &eq,
            &mut eq_proc,
            44_100,
            &karaoke,
            1.0,
            false,
            &out_mode,
            &browser_tx,
            &frames_out,
        );
        assert!(!watchdog.poll_at(
            true,
            false,
            frames_out.load(Ordering::Relaxed),
            t0 + Duration::from_secs(15)
        ));

        // Second underrun at t0 + 15s + 100ms: triggers once
        let _ = render_samples(
            &mut buf,
            &mut stash,
            &mut cons,
            &generation,
            2,
            2,
            &eq,
            &mut eq_proc,
            44_100,
            &karaoke,
            1.0,
            false,
            &out_mode,
            &browser_tx,
            &frames_out,
        );
        assert!(watchdog.poll_at(
            true,
            false,
            frames_out.load(Ordering::Relaxed),
            t0 + Duration::from_millis(15_100)
        ));

        // Does not repeat on subsequent polls while still stalled
        assert!(!watchdog.poll_at(
            true,
            false,
            frames_out.load(Ordering::Relaxed),
            t0 + Duration::from_secs(20)
        ));

        // Resumes when real audio frames are rendered, then stalls again after 15s
        prod.try_push(Chunk {
            generation: 1,
            data: ChunkData::F32(vec![0.1; 4]),
        })
        .unwrap();
        let _ = render_samples(
            &mut buf,
            &mut stash,
            &mut cons,
            &generation,
            2,
            2,
            &eq,
            &mut eq_proc,
            44_100,
            &karaoke,
            1.0,
            false,
            &out_mode,
            &browser_tx,
            &frames_out,
        );
        let t_resume = t0 + Duration::from_secs(21);
        assert!(!watchdog.poll_at(true, false, frames_out.load(Ordering::Relaxed), t_resume));
        assert!(watchdog.poll_at(
            true,
            false,
            frames_out.load(Ordering::Relaxed),
            t_resume + Duration::from_secs(16)
        ));

        // Live streams and paused/stopped playback never trigger a stall alert
        assert!(!watchdog.poll_at(
            true,
            true,
            frames_out.load(Ordering::Relaxed),
            t_resume + Duration::from_secs(32)
        ));
        assert!(!watchdog.poll_at(
            false,
            false,
            frames_out.load(Ordering::Relaxed),
            t_resume + Duration::from_secs(50)
        ));
    }
}
