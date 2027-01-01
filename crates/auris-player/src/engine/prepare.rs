//! Background preparation of the next track's URI (#832): what opening the
//! next track would resolve (Spotify copy, YouTube link) is resolved while
//! the current track plays, so the transition finds it in the caches — no
//! yt-dlp extraction at transition time, which is what tripped YouTube's
//! rate limit during the skip storm.

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, mpsc};

use auris_core::{PlayStatus, public_link};
use auris_sources::SourcesManager;

use super::{Engine, lock};

/// Message from the background preparation task to the engine.
pub(in crate::engine) enum PrepareMsg {
    /// The URI was prepared (caches warmed).
    Done(String),
    /// The preparation failed (the URI will be resolved again at open time).
    Failed(String),
}

/// Handle to the background preparation of the next track's URI.
pub(in crate::engine) struct PrepareHandle {
    msg_rx: mpsc::Receiver<PrepareMsg>,
    cancel: Arc<AtomicBool>,
}

impl PrepareHandle {
    /// Asks the task to give up and returns at once (#860). The engine
    /// thread never waits for it: a preparation blocked in a yt-dlp
    /// extraction or a Spotify search is not interruptible, and waiting
    /// for it froze Next/Stop for up to 3 s. The task is best-effort: it
    /// sees `cancel` before its next search or extraction (#869) and its
    /// result goes to a dropped channel.
    fn stop(self) {
        self.cancel.store(true, Ordering::SeqCst);
    }
}

/// Spawns the background preparation of `uri`: resolves what opening it
/// would resolve (Spotify copy, YouTube link) without opening it.
fn spawn_prepare(sources: Arc<SourcesManager>, uri: String) -> PrepareHandle {
    let (msg_tx, msg_rx) = mpsc::channel();
    let cancel = Arc::new(AtomicBool::new(false));
    let cancel2 = cancel.clone();
    // Detached on purpose (#860): `PrepareHandle::stop` never joins.
    std::thread::spawn(move || {
        let rt = match tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
        {
            Ok(r) => r,
            Err(_) => return,
        };
        rt.block_on(async {
            match sources.prepare_uri(&uri, cancel2).await {
                Ok(()) => {
                    let _ = msg_tx.send(PrepareMsg::Done(uri));
                }
                Err(_) => {
                    let _ = msg_tx.send(PrepareMsg::Failed(uri));
                }
            }
        });
    });
    PrepareHandle { msg_rx, cancel }
}

impl Engine {
    /// Prepares the next track's URI in the background (#832), one at a
    /// time. Called from the engine tick loop: the first tick after the
    /// current track starts playing computes the next URI once (stored in
    /// `prepare_done_uri` so the next index is not recomputed every ~200 ms
    /// tick) and spawns the preparation. It only peeks the shuffle cycle.
    pub(super) fn maybe_prepare_next(&mut self) {
        // A preparation is in flight: poll its result, nothing else to do.
        if self.prepare_next.is_some() {
            let mut msgs = Vec::new();
            if let Some(h) = &self.prepare_next {
                while let Ok(msg) = h.msg_rx.try_recv() {
                    msgs.push(msg);
                }
            }
            for msg in msgs {
                self.handle_prepare_msg(msg);
            }
            return;
        }
        // Already prepared (or preparing) for this current track.
        if self.prepare_done_uri.is_some() {
            return;
        }
        if lock::read(&self.state).status != PlayStatus::Playing || !self.opened {
            return;
        }
        // Repeat one: the next track is the current one, already in the caches.
        if lock::read(&self.state).repeat == auris_core::RepeatMode::One {
            self.prepare_done_uri = self.pending_uri.clone();
            return;
        }
        // peek only: the shuffle cycle cursor must not move before the
        // track actually starts (#838)
        let Some(idx) = self.peek_next_index() else {
            return;
        };
        let uri = lock::read(&self.state)
            .queue
            .get(idx)
            .map(|t| t.uri.clone());
        let Some(uri) = uri else { return };
        // Repeat one: the "next" track is the current one, nothing to prepare.
        if self.pending_uri.as_deref() == Some(uri.as_str()) {
            self.prepare_done_uri = Some(uri);
            return;
        }
        tracing::debug!(
            "engine: préparation piste suivante #{idx} ({})",
            public_link(&uri)
        );
        self.prepare_done_uri = Some(uri.clone());
        self.prepare_next = Some(spawn_prepare(self.sources.clone(), uri));
    }

    fn handle_prepare_msg(&mut self, msg: PrepareMsg) {
        match msg {
            PrepareMsg::Done(uri) => {
                tracing::debug!("engine: piste suivante prête ({})", public_link(&uri));
            }
            PrepareMsg::Failed(uri) => {
                // Best-effort: the open at transition time will resolve again.
                tracing::debug!("engine: préparation de {} échouée", public_link(&uri));
            }
        }
        if let Some(h) = self.prepare_next.take() {
            h.stop();
        }
    }

    /// Cancels any in-flight preparation and forgets the prepared URI:
    /// called when the current track changes or playback stops.
    pub(super) fn clear_prepare(&mut self) {
        if let Some(h) = self.prepare_next.take() {
            h.stop();
        }
        if let Some((_, h)) = self.prepare_opening.take() {
            h.stop();
        }
        self.prepare_done_uri = None;
    }

    /// `clear_prepare` when `opening` starts. If it is the track under
    /// preparation, the preparation goes on: the open waits for it and
    /// reuses what it found (#869), until another track starts (#1170).
    pub(super) fn clear_prepare_for(&mut self, opening: &str) {
        let goes_on = if self.prepare_done_uri.as_deref() == Some(opening) {
            self.prepare_next.take().map(|h| (opening.to_string(), h))
        } else {
            self.prepare_opening.take_if(|(uri, _)| uri == opening)
        };
        self.clear_prepare();
        self.prepare_opening = goes_on;
    }
}

#[cfg(test)]
mod tests {
    use std::time::{Duration, Instant};

    use auris_core::{PlayStatus, Track};

    use super::super::WorkerMsg;
    use super::super::lock;
    use super::super::tests::preload_test_engine;
    use super::*;
    use crate::decoder::OutputSpec;
    use crate::output::make_ring;

    const CURRENT: &str = "src://local/current.wav";
    const NEXT: &str = "src://local/next.wav";

    fn playing_engine() -> super::super::Engine {
        let mut engine = preload_test_engine(NEXT);
        engine.pending_uri = Some(CURRENT.into());
        engine.opened = true;
        engine
    }

    fn cleanup(mut engine: super::super::Engine) {
        engine.clear_prepare();
        engine.stop_playback();
    }

    #[test]
    fn prepare_spawns_once_for_the_next_track_832() {
        let mut engine = playing_engine();
        engine.maybe_prepare_next();
        assert!(
            engine.prepare_next.is_some(),
            "a preparation must be spawned for the next track"
        );
        assert_eq!(engine.prepare_done_uri.as_deref(), Some(NEXT));
        // Second tick: the preparation is in flight, no new spawn, and
        // the next index is not recomputed. Not the preparation of above: its
        // file does not exist, so it can end before this tick.
        let (_msg_tx, msg_rx) = mpsc::channel();
        let cancel = Arc::new(AtomicBool::new(false));
        engine.prepare_next = Some(PrepareHandle {
            msg_rx,
            cancel: cancel.clone(),
        });
        engine.maybe_prepare_next();
        let handle = engine.prepare_next.as_ref().expect("still in flight");
        assert!(Arc::ptr_eq(&handle.cancel, &cancel), "a second spawn");
        cleanup(engine);
    }

    /// With the shuffle cycle of #838, `next_index()` advances the cycle
    /// cursor: preparing must only peek, or the prepared track is consumed
    /// and the real transition skips it (it is never played in the cycle).
    #[test]
    fn prepare_does_not_move_the_shuffle_cycle_832() {
        let mut engine = playing_engine();
        {
            let mut st = lock::write(&engine.state);
            st.queue = (0..6)
                .map(|i| Track::new(format!("src://local/{i}.wav"), "t".into()))
                .collect();
            st.queue_index = Some(0);
            st.shuffle = true;
        }
        engine.maybe_prepare_next();
        let prepared = engine.prepare_done_uri.clone();
        assert!(prepared.is_some());
        let idx = engine.next_index().expect("the cycle has tracks left");
        let played = lock::read(&engine.state).queue[idx].uri.clone();
        assert_eq!(
            prepared.as_deref(),
            Some(played.as_str()),
            "the prepared track must be the one the transition plays"
        );
        cleanup(engine);
    }

    #[test]
    fn prepare_skips_when_not_playing_832() {
        let mut engine = playing_engine();
        lock::write(&engine.state).status = PlayStatus::Paused;
        engine.maybe_prepare_next();
        assert!(engine.prepare_next.is_none());
        assert!(engine.prepare_done_uri.is_none());
        cleanup(engine);
    }

    #[test]
    fn prepare_skips_when_track_not_opened_832() {
        let mut engine = playing_engine();
        engine.opened = false;
        engine.maybe_prepare_next();
        assert!(engine.prepare_next.is_none());
        cleanup(engine);
    }

    #[test]
    fn prepare_skips_repeat_one_832() {
        let mut engine = playing_engine();
        // Repeat one: the next track is the current one, already cached.
        {
            let mut st = lock::write(&engine.state);
            st.queue = vec![
                Track::new(CURRENT.into(), "current".into()),
                Track::new(NEXT.into(), "next".into()),
            ]
            .into();
            st.queue_index = Some(0);
            st.repeat = auris_core::RepeatMode::One;
        }
        engine.maybe_prepare_next();
        assert!(
            engine.prepare_next.is_none(),
            "repeat one must not prepare the next queue track"
        );
        assert_eq!(engine.prepare_done_uri.as_deref(), Some(CURRENT));
        cleanup(engine);
    }

    #[test]
    fn start_track_clears_prepare_state_832() {
        let mut engine = playing_engine();
        engine.maybe_prepare_next();
        assert!(engine.prepare_next.is_some());
        engine.start_track(CURRENT.into(), None);
        assert!(engine.prepare_next.is_none());
        assert!(engine.prepare_done_uri.is_none());
        if let Some(w) = engine.worker.take() {
            w.stop();
        }
        if let Some(m) = engine.mixer.take() {
            m.stop();
        }
    }

    /// Whether starting `opening` cancels a running preparation of NEXT.
    fn cancelled_by_opening(opening: &str) -> bool {
        cancelled_after(&[opening])
    }

    /// The same after several tracks started one after the other.
    fn cancelled_after(openings: &[&str]) -> bool {
        let mut engine = playing_engine();
        let cancel = Arc::new(AtomicBool::new(false));
        let (_msg_tx, msg_rx) = mpsc::channel();
        engine.prepare_next = Some(PrepareHandle {
            msg_rx,
            cancel: cancel.clone(),
        });
        engine.prepare_done_uri = Some(NEXT.into());
        for opening in openings {
            engine.start_track(opening.to_string(), None);
        }
        assert!(engine.prepare_next.is_none());
        assert!(engine.prepare_done_uri.is_none());
        let cancelled = cancel.load(Ordering::SeqCst);
        cleanup(engine);
        cancelled
    }

    /// The usual Next opens the track under preparation: cancelling it would
    /// run the same searches a second time.
    #[test]
    fn opening_the_track_under_preparation_lets_it_end_869() {
        assert!(!cancelled_by_opening(NEXT));
    }

    #[test]
    fn opening_another_track_cancels_the_preparation_869() {
        assert!(cancelled_by_opening(CURRENT));
    }

    /// Two quick Next: the first one opens the track under preparation, the
    /// second one skips it.
    #[test]
    fn a_track_skipped_while_it_opens_is_no_longer_prepared_1170() {
        assert!(cancelled_after(&[NEXT, CURRENT]));
        // opened again (another output format): its preparation still helps
        assert!(!cancelled_after(&[NEXT, NEXT]));
    }

    #[test]
    fn stop_playback_clears_prepare_state_832() {
        let mut engine = playing_engine();
        engine.maybe_prepare_next();
        assert!(engine.prepare_next.is_some());
        engine.stop_playback();
        assert!(engine.prepare_next.is_none());
        assert!(engine.prepare_done_uri.is_none());
    }

    #[test]
    fn prepare_done_message_releases_the_handle_832() {
        let mut engine = playing_engine();
        engine.maybe_prepare_next();
        assert!(engine.prepare_next.is_some());
        // Simulate the preparation completing successfully.
        engine.handle_prepare_msg(PrepareMsg::Done(NEXT.into()));
        assert!(engine.prepare_next.is_none());
        // The URI stays marked as prepared: no re-spawn on the next tick.
        engine.maybe_prepare_next();
        assert!(engine.prepare_next.is_none());
        cleanup(engine);
    }

    #[test]
    fn prepare_failed_message_releases_the_handle_832() {
        let mut engine = playing_engine();
        engine.maybe_prepare_next();
        assert!(engine.prepare_next.is_some());
        engine.handle_prepare_msg(PrepareMsg::Failed(NEXT.into()));
        assert!(engine.prepare_next.is_none());
        // Best-effort: the URI stays marked, no retry loop every tick.
        engine.maybe_prepare_next();
        assert!(engine.prepare_next.is_none());
        cleanup(engine);
    }

    /// Handle of a preparation stuck in a blocking extraction (a yt-dlp
    /// process that does not return) until `release` is set.
    fn blocked_handle(release: Arc<AtomicBool>) -> PrepareHandle {
        let (_msg_tx, msg_rx) = mpsc::channel();
        std::thread::spawn(move || {
            while !release.load(Ordering::SeqCst) {
                std::thread::sleep(Duration::from_millis(5));
            }
        });
        PrepareHandle {
            msg_rx,
            cancel: Arc::new(AtomicBool::new(false)),
        }
    }

    /// #860: Next/Stop on the engine thread must not wait for a preparation
    /// stuck in a blocking extraction: `clear_prepare` used to wait up to
    /// 3 s for the task to exit, freezing the command loop.
    #[test]
    fn clear_prepare_does_not_wait_for_a_blocked_preparation_860() {
        let release = Arc::new(AtomicBool::new(false));
        let mut engine = playing_engine();
        engine.prepare_next = Some(blocked_handle(release.clone()));
        engine.prepare_done_uri = Some(NEXT.into());
        let t0 = Instant::now();
        engine.clear_prepare();
        let waited = t0.elapsed();
        release.store(true, Ordering::SeqCst);
        assert!(engine.prepare_next.is_none());
        assert!(engine.prepare_done_uri.is_none());
        assert!(
            waited < Duration::from_millis(50),
            "clear_prepare blocked the engine thread for {waited:?}"
        );
        cleanup(engine);
    }

    /// Review iter 1 (#832): after a gapless/crossfade promotion, B becomes
    /// the current track WITHOUT start_track. `prepare_done_uri` still held
    /// B's URI, so `maybe_prepare_next` returned early during the whole
    /// playback of B and C was never prepared — the extractions moved back
    /// to the preload (~1 s before each track end), exactly what volet (b)
    /// was meant to spread out. `promote_pending` must re-arm the
    /// preparation of the next track.
    #[test]
    fn gapless_promotion_rearms_prepare_832() {
        const THIRD: &str = "src://local/third.wav";
        let mut engine = playing_engine();
        // Queue: A (current), B (next), C (third).
        {
            let mut st = lock::write(&engine.state);
            st.queue = vec![
                Track::new(CURRENT.into(), "current".into()),
                Track::new(NEXT.into(), "next".into()),
                Track::new(THIRD.into(), "third".into()),
            ]
            .into();
            st.queue_index = Some(0);
        }
        // A plays: B is prepared in the background and the preparation
        // completes (the URI stays marked for the current track).
        engine.maybe_prepare_next();
        assert_eq!(engine.prepare_done_uri.as_deref(), Some(NEXT));
        engine.handle_prepare_msg(PrepareMsg::Done(NEXT.into()));
        assert!(engine.prepare_next.is_none());

        // End of A: B was preloaded (crossfade, same format), its Ready
        // promotes it to the current track WITHOUT start_track. Gapless takes
        // the same path (`become_current`) once B is heard.
        engine.crossfade_ms.store(1_000, Ordering::SeqCst);
        engine.maybe_preload();
        assert!(engine.pending_next.is_some());
        let (_prod, cons) = make_ring(2);
        engine.handle_pending_msg(WorkerMsg::Ready {
            spec: OutputSpec {
                rate: 44_100,
                channels: 2,
                bits: 16,
                is_dsd_dop: false,
            },
            meta: Box::default(),
            duration: Some(10.0),
            cons,
        });
        assert_eq!(lock::read(&engine.state).queue_index, Some(1));

        // The prepare state must be re-armed: B's URI must not stay marked
        // as the prepared next track.
        assert!(
            engine.prepare_done_uri.is_none(),
            "stale prepare_done_uri after promotion: {:?}",
            engine.prepare_done_uri
        );
        // While B plays, C must be prepared.
        engine.maybe_prepare_next();
        assert!(
            engine.prepare_next.is_some(),
            "C must be prepared while B plays"
        );
        assert_eq!(engine.prepare_done_uri.as_deref(), Some(THIRD));
        cleanup(engine);
    }
}
