//! Adding tracks to the queue.

use auris_core::Track;

use super::{Command, PlayerEngine, lock};

impl PlayerEngine {
    pub fn enqueue(&self, t: Track) {
        // synchronous state update (like set_volume): the POST /api/queue/append
        // returns an up-to-date state without waiting for the engine thread to process the
        // command (otherwise the response may miss the just-added tracks).
        // Lock ordering: state → shuffle_order (#838 iter 3): the cycle
        // adjustment happens inside the state critical section so an
        // interleaved engine-thread removal cannot corrupt the permutation.
        {
            let mut st = lock::write(&self.state);
            st.queue.push(t.clone());
            let new_idx = st.queue.len() - 1;
            // the shuffle cycle takes the new track, unheard (#838)
            if let Some(o) = lock::write(&self.shuffle_order).as_mut() {
                o.on_append(new_idx, st.queue_index);
            }
        }
        self.send(Command::Enqueue(Box::new(t)));
    }
    /// "Play next": inserts the tracks right after the current track.
    pub fn enqueue_next(&self, tracks: Vec<Track>) {
        // synchronous state update (like enqueue): a caller reading
        // state().queue right after (e.g. POST /api/queue/add-next) must see
        // the tracks without waiting for the engine thread to process the
        // command, otherwise the HTTP response races the engine thread.
        // Lock ordering: state → shuffle_order (#838 iter 3), same reason as
        // enqueue.
        if !tracks.is_empty() {
            let (pos, n) = {
                let mut st = lock::write(&self.state);
                // insertion right after the current track (start if nothing is playing)
                let pos = st
                    .queue_index
                    .map(|i| (i + 1).min(st.queue.len()))
                    .unwrap_or(0);
                let n = tracks.len();
                st.queue.splice(pos..pos, tracks);
                // the shuffle cycle shifts and takes the new tracks, unheard (#838)
                if let Some(o) = lock::write(&self.shuffle_order).as_mut() {
                    o.on_insert(pos, n, st.queue_index);
                }
                (pos, n)
            };
            tracing::debug!("engine: {n} piste(s) inseree(s) en position {pos}");
        }
        self.send(Command::EnqueueNext);
    }
}
