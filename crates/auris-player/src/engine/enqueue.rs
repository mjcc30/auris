//! Adding tracks to the queue.

use auris_core::{PlayerState, Track};

use super::{Command, PlayerEngine, lock};

impl PlayerEngine {
    pub fn enqueue(&self, t: Track) {
        self.enqueue_all(vec![t]);
    }
    /// Adds the tracks at the end of the queue in one edit: one version of the
    /// queue, one event, and at most one copy for the readers that hold it (#1023).
    pub fn enqueue_all(&self, tracks: Vec<Track>) {
        if !tracks.is_empty() {
            self.insert(tracks, |st| st.queue.len());
        }
    }
    /// "Play next": inserts the tracks right after the current track.
    pub fn enqueue_next(&self, tracks: Vec<Track>) {
        if !tracks.is_empty() {
            // start of the queue if nothing is playing
            self.insert(tracks, |st| {
                st.queue_index.map_or(0, |i| (i + 1).min(st.queue.len()))
            });
        }
    }
    /// Inserts the tracks at `at`, at the end if it is past it. Returns the
    /// number of the first new entry (`Queue::ids`), `None` without tracks.
    pub fn enqueue_at(&self, at: usize, tracks: Vec<Track>) -> Option<u32> {
        self.insert(tracks, |_| at)
    }

    /// Synchronous state update (like set_volume): a caller reading the state
    /// right after (e.g. the answer of POST /api/queue/append) sees the tracks
    /// without waiting for the engine thread.
    /// Lock ordering: state → shuffle_order (#838 iter 3): the cycle
    /// adjustment happens inside the state critical section so an
    /// interleaved engine-thread removal cannot corrupt the permutation.
    fn insert(&self, tracks: Vec<Track>, at: impl FnOnce(&PlayerState) -> usize) -> Option<u32> {
        let n = tracks.len();
        let mut st = lock::write(&self.state);
        let pos = at(&st).min(st.queue.len());
        let first = st.queue.insert(pos, tracks);
        // the track that plays may be pushed further
        st.queue_index = st.queue_index.map(|i| if i >= pos { i + n } else { i });
        // the shuffle cycle shifts and takes the new tracks, unheard (#838)
        if let Some(o) = lock::write(&self.shuffle_order).as_mut() {
            o.on_insert(pos, n, st.queue_index);
        }
        drop(st);
        tracing::debug!("engine: {n} piste(s) inseree(s) en position {pos}");
        self.send(Command::Enqueued);
        first
    }
}
