//! What the engine does when the current track fails to open or decode
//! (#550, #832): stop on it, or skip to the next one, never in a burst.

use std::time::{Duration, Instant};

use auris_core::{PlayStatus, UnresolvableAction};

use super::{Engine, lock};

/// Wait before the first automatic skip over a failed track (#832). Every
/// skip opens the next track, and opening a Spotify or YouTube track runs
/// yt-dlp: skipping at once burned a whole queue in seconds and tripped
/// YouTube's rate limit ("Sign in to confirm you're not a bot").
pub(super) const MIN_SKIP_DELAY: Duration = Duration::from_secs(5);

/// Longest wait between two automatic skips.
pub(super) const MAX_SKIP_DELAY: Duration = Duration::from_secs(60);

/// Wait before skipping after the n-th failure in a row: doubled for each
/// further failure, up to [`MAX_SKIP_DELAY`].
pub(super) fn skip_delay(failures_in_a_row: usize) -> Duration {
    let doublings = failures_in_a_row.saturating_sub(1).min(8) as u32;
    (MIN_SKIP_DELAY * (1u32 << doublings)).min(MAX_SKIP_DELAY)
}

impl Engine {
    /// The current track's worker reported an error.
    pub(super) fn on_track_error(&mut self, e: &str, now: Instant) {
        tracing::error!("worker: {e}");
        self.publish_msg("error", e);
        // Never retry a URI that already failed in this streak: with repeat
        // on, next_index() can return the same (dead) index forever (#550).
        let failed = self.pending_uri.clone().unwrap_or_default();
        if !failed.is_empty() && self.error_streak.contains(&failed) {
            self.error_streak.clear();
            self.stop_on_failed_track();
            return;
        }
        if !failed.is_empty() {
            self.error_streak.push(failed);
        }
        // A track that never opened could not be resolved: the setting
        // decides. One that failed while playing goes on as before.
        if !self.opened && self.playback.on_unresolvable == UnresolvableAction::Stop {
            self.stop_on_failed_track();
            return;
        }
        let wait = skip_delay(self.error_streak.len());
        self.pending_skip = Some(now + wait);
        self.publish_msg("info", &format!("titre suivant dans {} s", wait.as_secs()));
    }

    /// Opens the next track once the wait set by `on_track_error` is over.
    pub(super) fn maybe_skip(&mut self, now: Instant) {
        let Some(at) = self.pending_skip else { return };
        if now < at {
            return;
        }
        self.pending_skip = None;
        if let Some(i) = self.next_index() {
            self.play_queue_index(i);
        } else {
            self.stop_playback();
        }
    }

    /// Stops on the failed track and keeps it selected: Next goes on from
    /// it, Play retries it.
    pub(super) fn stop_on_failed_track(&mut self) {
        let index = lock::read(&self.state).queue_index;
        self.stop_playback();
        lock::write(&self.state).queue_index = index;
        self.publish();
    }

    /// Anti-stall watchdog poll. Nothing plays while a skip waits, which is
    /// no stall.
    pub(super) fn stall_suspected(&mut self, now: Instant) -> bool {
        let (status, is_live) = {
            let st = lock::read(&self.state);
            (st.status, st.is_live)
        };
        let playing = status == PlayStatus::Playing && self.pending_skip.is_none();
        let frames = self.frames_out.load(std::sync::atomic::Ordering::SeqCst);
        self.stall.poll_at(playing, is_live, frames, now)
    }
}

#[cfg(test)]
mod tests {
    use std::time::{Duration, Instant};

    use auris_core::{PlayStatus, Track, UnresolvableAction};

    use super::super::lock;
    use super::super::tests::preload_test_engine;
    use super::*;

    const CURRENT: &str = "src://local/current.wav";
    const NEXT: &str = "src://dead/next.flac";

    fn failing_engine(action: UnresolvableAction) -> super::super::Engine {
        let mut engine = preload_test_engine(NEXT);
        engine.playback.on_unresolvable = action;
        engine.pending_uri = Some(CURRENT.into());
        engine
    }

    fn cleanup(mut engine: super::super::Engine) {
        engine.stop_playback();
    }

    #[test]
    fn skip_delay_doubles_then_caps_832() {
        let secs: Vec<u64> = (0..7).map(|n| skip_delay(n).as_secs()).collect();
        assert_eq!(secs, [5, 5, 10, 20, 40, 60, 60]);
        assert_eq!(skip_delay(usize::MAX), MAX_SKIP_DELAY);
    }

    #[test]
    fn unresolvable_track_stops_by_default_832() {
        let mut engine = failing_engine(UnresolvableAction::Stop);
        engine.on_track_error("ouverture spotify:track:x: introuvable", Instant::now());
        let st = lock::read(&engine.state).clone();
        assert_eq!(st.status, PlayStatus::Stopped);
        // the failed track stays selected: Next goes on from it, Play retries it
        assert_eq!(st.queue_index, Some(0));
        assert!(engine.pending_skip.is_none());
        assert!(engine.worker.is_none(), "no other track may be opened");
        cleanup(engine);
    }

    #[test]
    fn skip_waits_before_opening_the_next_track_832() {
        let mut engine = failing_engine(UnresolvableAction::Skip);
        let t0 = Instant::now();
        engine.on_track_error("ouverture spotify:track:x: introuvable", t0);
        assert_eq!(engine.pending_skip, Some(t0 + MIN_SKIP_DELAY));
        assert!(
            engine.worker.is_none(),
            "the next track must not open at once"
        );

        engine.maybe_skip(t0 + MIN_SKIP_DELAY - Duration::from_millis(1));
        assert_eq!(lock::read(&engine.state).queue_index, Some(0));
        assert!(engine.worker.is_none());

        engine.maybe_skip(t0 + MIN_SKIP_DELAY);
        assert_eq!(lock::read(&engine.state).queue_index, Some(1));
        assert!(engine.worker.is_some(), "the next track is opened");
        assert!(engine.pending_skip.is_none());
        cleanup(engine);
    }

    /// The burst of #832: a queue of 25 tracks that cannot be opened went by
    /// in about 35 s (one open every 1.4 s). With `skip`, the delays grow
    /// and at most 4 opens happen in the first minute.
    #[test]
    fn skip_never_bursts_through_a_dead_queue_832() {
        let mut engine = failing_engine(UnresolvableAction::Skip);
        {
            let mut st = lock::write(&engine.state);
            st.queue = (0..25)
                .map(|i| Track::new(format!("src://dead/{i}.flac"), format!("t{i}")))
                .collect();
            st.queue_index = Some(0);
        }
        engine.pending_uri = Some("src://dead/0.flac".into());
        let t0 = Instant::now();
        let mut now = t0;
        let mut opens = vec![t0];
        while now < t0 + Duration::from_secs(60) {
            engine.on_track_error("ouverture: introuvable", now);
            let Some(at) = engine.pending_skip else { break };
            now = at;
            engine.maybe_skip(now);
            opens.push(now);
        }
        let in_first_minute = opens
            .iter()
            .filter(|t| **t < t0 + Duration::from_secs(60))
            .count();
        assert!(in_first_minute <= 4, "{in_first_minute} opens in 60 s");
        cleanup(engine);
    }

    #[test]
    fn a_failure_after_the_track_started_still_skips_832() {
        let mut engine = failing_engine(UnresolvableAction::Stop);
        engine.opened = true; // decode error in the middle of the track
        let t0 = Instant::now();
        engine.on_track_error("decode: flux coupé", t0);
        assert_eq!(engine.pending_skip, Some(t0 + MIN_SKIP_DELAY));
        cleanup(engine);
    }

    #[test]
    fn pause_or_stop_cancels_a_pending_skip_832() {
        let mut engine = failing_engine(UnresolvableAction::Skip);
        engine.on_track_error("ouverture: introuvable", Instant::now());
        engine.pause();
        assert!(engine.pending_skip.is_none());
        assert_eq!(lock::read(&engine.state).status, PlayStatus::Stopped);
        assert_eq!(lock::read(&engine.state).queue_index, Some(0));

        let mut engine = failing_engine(UnresolvableAction::Skip);
        engine.on_track_error("ouverture: introuvable", Instant::now());
        engine.stop_playback();
        assert!(engine.pending_skip.is_none());
    }

    #[test]
    fn no_stall_warning_while_a_skip_waits_832() {
        let mut engine = failing_engine(UnresolvableAction::Skip);
        let t0 = Instant::now();
        engine.on_track_error("ouverture: introuvable", t0);
        assert!(!engine.stall_suspected(t0 + Duration::from_secs(30)));
        cleanup(engine);
    }
}
