//! Moving through the queue, pause and resume.

use auris_core::{PlayStatus, RepeatMode};

use super::{Engine, lock, queue};

impl Engine {
    pub(super) fn play_queue_index(&mut self, idx: usize) {
        let track = {
            let st = lock::read(&self.state);
            st.queue.get(idx).cloned()
        };
        if let Some(t) = track {
            {
                let mut st = lock::write(&self.state);
                st.queue_index = Some(idx);
                // #770: reflect the requested track immediately — the
                // previous one must not stay frozen in the UI until `Ready`
                // arrives (which may never come if the opening blocks or
                // fails). `handle_worker_msg` refines it with the decoder
                // metadata when `Ready` lands.
                st.current = Some(t.clone());
                st.position_secs = 0.0;
                st.duration_secs = t.duration_secs.unwrap_or(0.0);
            }
            self.start_track(t.uri.clone(), None);
            self.set_status(PlayStatus::Playing);
            self.publish();
        }
    }

    /// Transition after EndOfTrack actually consumed (output ring
    /// drained): repeat one, next track, or stop.
    pub(super) fn advance_after_eot(&mut self) {
        // the track ended before B's preload was ready:
        // we drop the crossfade, normal transition
        if let Some(p) = self.pending_next.take() {
            p.worker.stop();
        }
        let repeat = lock::read(&self.state).repeat;
        if repeat == RepeatMode::One {
            let uri = lock::read(&self.state)
                .current
                .as_ref()
                .map(|t| t.uri.clone());
            if let Some(uri) = uri {
                self.start_track(uri, Some(0.0));
            }
        } else if let Some(i) = self.next_index() {
            self.play_queue_index(i);
        } else {
            self.stop_playback();
        }
    }

    pub(super) fn next_index(&mut self) -> Option<usize> {
        let (flags, n, index, shuffle, repeat, skip_ai) = {
            let st = lock::read(&self.state);
            (
                st.queue
                    .iter()
                    .map(|t| t.ai_flag.unwrap_or(false))
                    .collect::<Vec<_>>(),
                st.queue.len(),
                st.queue_index,
                st.shuffle,
                st.repeat,
                self.playback.skip_ai,
            )
        };
        if skip_ai {
            queue::next_index_skip_ai(&flags, index, shuffle, repeat, self.rng.next())
        } else {
            queue::next_index(n, index, shuffle, repeat, self.rng.next())
        }
    }

    pub(super) fn prev_index(&mut self) -> Option<usize> {
        let (n, index, position_secs, shuffle, repeat) = {
            let st = lock::read(&self.state);
            (
                st.queue.len(),
                st.queue_index,
                st.position_secs,
                st.shuffle,
                st.repeat,
            )
        };
        queue::prev_index(n, index, position_secs, shuffle, repeat, self.rng.next())
    }

    pub(super) fn pause(&mut self) {
        if lock::read(&self.state).status == PlayStatus::Stopped {
            return; // nothing to pause
        }
        if let Some(o) = &mut self.output {
            o.pause();
        }
        self.set_status(PlayStatus::Paused);
        self.publish();
    }

    /// Goes on after a pause; after a stop, restarts the track shown: the
    /// decoder has ended and there is nothing left to go on with (#822).
    pub(super) fn resume(&mut self) {
        let stopped_at = {
            let st = lock::read(&self.state);
            let shown = st.current.as_ref().map(|t| &t.uri);
            (st.status == PlayStatus::Stopped).then(|| {
                st.queue_index
                    .or_else(|| st.queue.iter().position(|t| Some(&t.uri) == shown))
                    .unwrap_or(0)
            })
        };
        if let Some(i) = stopped_at {
            self.play_queue_index(i);
            return;
        }
        // paused with nothing opened (queue restored at start, #837): opens
        // the track shown at the position shown
        if self.worker.is_none() {
            let shown = {
                let st = lock::read(&self.state);
                st.current
                    .as_ref()
                    .map(|t| (t.uri.clone(), st.position_secs))
            };
            if let Some((uri, pos)) = shown {
                self.start_track(uri, (pos > 0.0).then_some(pos));
                self.set_status(PlayStatus::Playing);
                self.publish();
                return;
            }
        }
        if let Some(o) = &mut self.output {
            o.resume();
        }
        self.set_status(PlayStatus::Playing);
        self.publish();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::queue_store::SavedQueue;

    fn saved() -> SavedQueue {
        SavedQueue {
            tracks: (0..10)
                .map(|i| auris_core::Track::new(format!("src://nas/{i:02}.flac"), "nas".into()))
                .collect(),
            index: Some(4),
            position_secs: 90.0,
            shuffle: true,
            repeat: RepeatMode::All,
        }
    }

    fn restored(saved: SavedQueue) -> Engine {
        let mut e = super::super::tests::preload_test_engine("src://local/next.wav");
        // a fresh start: nothing playing
        e.mixer = None;
        lock::write(&e.state).status = PlayStatus::Stopped;
        saved.apply_to(&mut lock::write(&e.state));
        e
    }

    #[test]
    fn a_restored_queue_is_paused_on_its_track_and_position_837() {
        let e = restored(saved());
        let st = lock::read(&e.state).clone();
        assert_eq!(st.status, PlayStatus::Paused);
        assert_eq!(st.queue.len(), 10);
        assert_eq!(st.queue_index, Some(4));
        assert_eq!(
            st.current.as_ref().map(|t| t.uri.as_str()),
            Some("src://nas/04.flac")
        );
        assert_eq!(st.position_secs, 90.0);
        assert!(st.shuffle);
        assert_eq!(st.repeat, RepeatMode::All);
        // nothing opened: no sound before the user resumes
        assert!(e.worker.is_none());
    }

    #[test]
    fn resuming_a_restored_queue_opens_the_track_at_its_position_837() {
        let mut e = restored(saved());
        e.resume();
        assert_eq!(lock::read(&e.state).status, PlayStatus::Playing);
        assert!(e.worker.is_some());
        assert_eq!(e.pending_uri.as_deref(), Some("src://nas/04.flac"));
        assert_eq!(e.seek_after_ready, Some(90.0));
        e.stop_playback();
    }

    #[test]
    fn a_saved_index_past_the_queue_restores_it_stopped_837() {
        let e = restored(SavedQueue {
            index: Some(10),
            ..saved()
        });
        let st = lock::read(&e.state).clone();
        assert_eq!(st.status, PlayStatus::Stopped);
        assert_eq!(st.queue.len(), 10);
        assert_eq!(st.queue_index, None);
        assert!(st.current.is_none());
    }
}
