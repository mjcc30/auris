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
        if self.pending_skip.is_some() {
            // nothing plays while a skip waits (#832): pausing stops on the
            // failed track, Play then retries it
            self.stop_on_failed_track();
            return;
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
        if let Some(o) = &mut self.output {
            o.resume();
        }
        self.set_status(PlayStatus::Playing);
        self.publish();
    }
}
