//! Moving through the queue, pause and resume.

use auris_core::{PlayStatus, RepeatMode, StopAfter};

use super::{Engine, lock};
use crate::{queue, shuffle};

impl Engine {
    pub(super) fn play_queue_index(&mut self, idx: usize) {
        // the played track becomes the current step of the shuffle cycle (#838)
        self.sync_shuffle_cursor(idx);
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
        let stop = self.stops_after_this();
        // the track ended before B's preload was ready:
        // we drop the crossfade, normal transition
        if let Some(p) = self.pending_next.take() {
            p.worker.stop();
        }
        let repeat = lock::read(&self.state).repeat;
        if stop {
            {
                let mut st = lock::write(&self.state);
                if st.stop_after == StopAfter::Once {
                    st.stop_after = StopAfter::No;
                }
            }
            self.stop_playback();
        } else if repeat == RepeatMode::One {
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

    /// Nothing follows the current track by itself (#1096). A track repeated
    /// alone goes on.
    pub(super) fn stops_after_this(&self) -> bool {
        let st = lock::read(&self.state);
        st.stop_after != StopAfter::No && st.repeat != RepeatMode::One
    }

    /// Creates the shuffle cycle order on first use (#838): a fresh
    /// permutation with the current track first. The queue length and
    /// current index are read fresh under the state lock (lock ordering:
    /// state → shuffle_order, #838 iter 3) so a concurrent enqueue cannot
    /// leave a track out of the cycle.
    fn ensure_shuffle_order(&mut self) {
        if lock::read(&self.shuffle_order).is_some() {
            return;
        }
        let st = lock::read(&self.state);
        let mut guard = lock::write(&self.shuffle_order);
        if guard.is_none() {
            *guard = Some(shuffle::ShuffleOrder::new(
                st.queue.len(),
                st.queue_index,
                &mut self.rng,
            ));
        }
    }

    /// Puts the shuffle cursor on the track actually playing (direct pick,
    /// crossfade promotion) (#838).
    pub(super) fn sync_shuffle_cursor(&self, idx: usize) {
        if let Some(o) = lock::write(&self.shuffle_order).as_mut() {
            o.sync_to(idx);
        }
    }

    /// Shuffle next: advances the cycle cursor, skipping AI-flagged tracks
    /// when "auto skip" is on (#122, #838).
    fn shuffle_next_index(
        &mut self,
        flags: &[bool],
        repeat: RepeatMode,
        skip_ai: bool,
    ) -> Option<usize> {
        let n = flags.len();
        self.ensure_shuffle_order();
        if !skip_ai {
            let mut guard = lock::write(&self.shuffle_order);
            return guard
                .as_mut()
                .and_then(|o| o.advance(repeat, &mut self.rng));
        }
        let mut last = None;
        for _ in 0..n {
            let cand = {
                let mut guard = lock::write(&self.shuffle_order);
                guard
                    .as_mut()
                    .and_then(|o| o.advance(repeat, &mut self.rng))
            };
            match cand {
                None => return last,
                Some(j) => {
                    if !flags.get(j).copied().unwrap_or(false) {
                        return Some(j);
                    }
                    last = Some(j);
                }
            }
        }
        last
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
        if shuffle && n > 1 && index.is_some() {
            self.shuffle_next_index(&flags, repeat, skip_ai)
        } else if skip_ai {
            queue::next_index_skip_ai(&flags, index, repeat)
        } else {
            queue::next_index(n, index, repeat)
        }
    }

    /// Next track without moving anything: the preload peek (#838). At the
    /// end of a shuffle cycle it returns `None` (no gapless across the
    /// cycle boundary; repeat all starts a fresh permutation at the
    /// transition itself).
    pub(super) fn peek_next_index(&mut self) -> Option<usize> {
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
        if shuffle && n > 1 && index.is_some() {
            self.ensure_shuffle_order();
            let guard = lock::read(&self.shuffle_order);
            return guard.as_ref().and_then(|o| {
                if skip_ai {
                    o.peek_next_skip_ai(&flags)
                } else {
                    o.peek_next()
                }
            });
        }
        if skip_ai {
            queue::next_index_skip_ai(&flags, index, repeat)
        } else {
            queue::next_index(n, index, repeat)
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
        if shuffle && n > 1 && index.is_some() && position_secs <= 3.0 {
            // previous step of the shuffle cycle (#838)
            self.ensure_shuffle_order();
            let mut guard = lock::write(&self.shuffle_order);
            return guard.as_mut().and_then(|o| o.retreat(repeat));
        }
        queue::prev_index(n, index, position_secs, repeat)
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
#[path = "transport_tests.rs"]
mod tests;
