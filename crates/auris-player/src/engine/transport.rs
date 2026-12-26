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
            shuffle_order: None,
        }
    }

    fn restored(saved: SavedQueue) -> Engine {
        let mut e = super::super::tests::preload_test_engine("src://local/next.wav");
        // a fresh start: nothing playing
        e.mixer = None;
        lock::write(&e.state).status = PlayStatus::Stopped;
        // same wiring as PlayerEngine::restore_queue (#837, #838)
        let order = saved.apply_to(&mut lock::write(&e.state));
        *lock::write(&e.shuffle_order) = order;
        e
    }

    /// Engine with an n-track queue, shuffle on, track 0 current.
    fn shuffle_engine(n: usize, repeat: RepeatMode) -> Engine {
        let e = super::super::tests::preload_test_engine("src://local/next.wav");
        {
            let mut st = lock::write(&e.state);
            st.queue = (0..n)
                .map(|i| auris_core::Track::new(format!("src://nas/{i:02}.flac"), "nas".into()))
                .collect();
            st.queue_index = Some(0);
            st.shuffle = true;
            st.repeat = repeat;
            st.status = PlayStatus::Playing;
            st.position_secs = 1.0;
        }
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

    #[test]
    fn shuffle_next_joue_chaque_piste_une_fois_puis_arrete_838() {
        let mut e = shuffle_engine(10, RepeatMode::Off);
        let mut played = vec![0];
        for _ in 0..9 {
            let i = e.next_index().unwrap();
            e.play_queue_index(i);
            played.push(i);
        }
        let mut sorted = played.clone();
        sorted.sort();
        assert_eq!(sorted, (0..10).collect::<Vec<_>>());
        // end of the cycle, repeat off: stop
        assert_eq!(e.next_index(), None);
        e.stop_playback();
    }

    #[test]
    fn shuffle_repeat_all_recommence_sans_la_derniere_838() {
        let mut e = shuffle_engine(6, RepeatMode::All);
        let mut played = vec![0];
        for _ in 0..5 {
            let i = e.next_index().unwrap();
            e.play_queue_index(i);
            played.push(i);
        }
        let last = *played.last().unwrap();
        let first = e.next_index().unwrap();
        assert_ne!(first, last);
        e.stop_playback();
    }

    #[test]
    fn shuffle_prev_recule_dans_le_cycle_838() {
        let mut e = shuffle_engine(5, RepeatMode::Off);
        let a = e.next_index().unwrap();
        e.play_queue_index(a);
        let b = e.next_index().unwrap();
        e.play_queue_index(b);
        // position <= 3 s: previous step of the cycle
        assert_eq!(e.prev_index(), Some(a));
        assert_eq!(e.prev_index(), Some(0));
        // position > 3 s: restart the current track (unchanged behavior)
        lock::write(&e.state).position_secs = 10.0;
        assert_eq!(e.prev_index(), Some(b));
        e.stop_playback();
    }

    #[test]
    fn shuffle_peek_ne_bouge_pas_le_cycle_838() {
        let mut e = shuffle_engine(5, RepeatMode::Off);
        let peeked = e.peek_next_index();
        // the real next returns the same track
        assert_eq!(e.next_index(), peeked);
        e.stop_playback();
    }

    /// Sequential mode with auto-skip AI on (#122): the preload peek must
    /// target the next non-AI track, exactly like `next_index` does —
    /// otherwise the preload (and a crossfade promotion) would land on an
    /// AI-flagged track the engine would never play (#838 iter 2).
    #[test]
    fn peek_sequentiel_respecte_skip_ai_838() {
        let mut e = super::super::tests::preload_test_engine("src://local/next.wav");
        {
            let mut st = lock::write(&e.state);
            let mut b = auris_core::Track::new("src://nas/b.flac".into(), "nas".into());
            b.ai_flag = Some(true);
            st.queue = vec![
                auris_core::Track::new("src://nas/a.flac".into(), "nas".into()),
                b,
                auris_core::Track::new("src://nas/c.flac".into(), "nas".into()),
            ]
            .into();
            st.queue_index = Some(0);
            st.shuffle = false;
            st.repeat = RepeatMode::Off;
            st.status = PlayStatus::Playing;
        }
        e.playback.skip_ai = true;
        // the peek skips the AI-flagged B and targets C, like the real next
        assert_eq!(e.peek_next_index(), Some(2));
        assert_eq!(e.next_index(), Some(2));
        e.stop_playback();
    }

    #[test]
    fn suppression_en_cours_ajuste_le_cycle_838() {
        let mut e = shuffle_engine(6, RepeatMode::Off);
        let mut played = vec![0usize];
        for _ in 0..2 {
            let i = e.next_index().unwrap();
            e.play_queue_index(i);
            played.push(i);
        }
        // remove an unheard track through the real command path
        let unheard = (0..6).find(|&j| !played.contains(&j)).unwrap();
        e.handle_command(super::super::Command::RemoveQueueItems(
            unheard..unheard + 1,
        ));
        // finishing the cycle: no heard track replayed, each remaining once
        let remap = |j: usize| if j > unheard { j - 1 } else { j };
        let mut rest = vec![];
        while let Some(i) = e.next_index() {
            e.play_queue_index(i);
            rest.push(i);
        }
        for h in played.iter().map(|&j| remap(j)) {
            assert!(!rest.contains(&h), "replayed heard track {h}");
        }
        let mut all: Vec<usize> = played.iter().map(|&j| remap(j)).collect();
        all.extend(rest);
        all.sort();
        let expected: Vec<usize> = (0..6)
            .filter(|&j| j != unheard)
            .map(|j| if j > unheard { j - 1 } else { j })
            .collect();
        assert_eq!(all, expected);
        e.stop_playback();
    }

    #[test]
    fn une_file_restauree_reprend_son_cycle_aleatoire_838() {
        // saved mid-cycle: track 4 playing, tracks 1, 2, 3 already heard
        let mut s = saved();
        s.repeat = RepeatMode::Off;
        s.shuffle_order = Some((vec![1, 2, 3, 4, 0, 5, 6, 7, 8, 9], 3));
        let mut e = restored(s);
        // next picks the track after 4 in the saved cycle
        assert_eq!(e.next_index(), Some(0));
        // the heard tracks are not replayed before the cycle ends
        let mut rest = vec![];
        while let Some(i) = e.next_index() {
            rest.push(i);
        }
        assert!(!rest.contains(&1) && !rest.contains(&2) && !rest.contains(&3));
        // played: the current track 4 + the unheard tracks of the cycle
        let mut all = vec![4, 0];
        all.extend(rest);
        all.sort();
        assert_eq!(all, vec![0, 4, 5, 6, 7, 8, 9]);
        e.stop_playback();
    }
}
