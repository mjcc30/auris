//! Adding tracks to the queue.

use auris_core::{PlayerState, Track};

use super::{Command, Engine, PlayerEngine, lock};
use crate::shuffle::ShuffleOrder;

/// Where tracks are added.
#[derive(Clone, Copy)]
enum Place {
    End,
    /// Right after the current track, first if nothing is playing.
    Next,
    At(usize),
}

/// Additions made while a command that replaces the queue is still to come: the
/// engine may be opening a sound card. They went into the old queue, which that
/// command then threw away with them (#1112): the engine adds them again.
///
/// Lock ordering: after `state` and `shuffle_order`.
#[derive(Default)]
pub(super) struct Late {
    /// Replacements asked for, and done by the engine.
    asked: u64,
    done: u64,
    /// With the number of replacements asked for before each one, and the number
    /// of its first entry in the queue.
    added: Vec<(u64, Place, Vec<Track>, Option<u32>)>,
}

/// Returns the number of the first new entry.
fn insert(
    st: &mut PlayerState,
    order: &mut Option<ShuffleOrder>,
    place: Place,
    tracks: Vec<Track>,
) -> Option<u32> {
    let n = tracks.len();
    let pos = match place {
        Place::End => st.queue.len(),
        Place::Next => st.queue_index.map_or(0, |i| i + 1),
        Place::At(at) => at,
    }
    .min(st.queue.len());
    let first = st.queue.insert(pos, tracks);
    // the track that plays may be pushed further
    st.queue_index = st.queue_index.map(|i| if i >= pos { i + n } else { i });
    // the shuffle cycle shifts and takes the new tracks, unheard (#838)
    if let Some(o) = order {
        o.on_insert(pos, n, st.queue_index);
    }
    tracing::debug!("engine: {n} piste(s) inseree(s) en position {pos}");
    first
}

impl Engine {
    /// The queue was just replaced, under the locks of `st` and `order`: adds
    /// what was asked for since.
    pub(super) fn add_late(&self, st: &mut PlayerState, order: &mut Option<ShuffleOrder>) {
        let mut late = lock::lock(&self.late);
        late.done = (late.done + 1).min(late.asked);
        let done = late.done;
        late.added.retain(|(asked, ..)| *asked >= done);
        for (_, place, tracks, first) in &mut late.added {
            // still there when it went before the current track, which stays
            if first.is_none_or(|id| st.queue.position_of(id).is_none()) {
                *first = insert(st, order, *place, tracks.clone());
            }
        }
        if done == late.asked {
            late.added.clear();
        }
    }
}

impl PlayerEngine {
    pub fn enqueue(&self, t: Track) {
        self.enqueue_all(vec![t]);
    }
    /// Adds the tracks at the end of the queue in one edit: one version of the
    /// queue, one event, and at most one copy for the readers that hold it (#1023).
    pub fn enqueue_all(&self, tracks: Vec<Track>) {
        self.add(tracks, Place::End);
    }
    /// "Play next": inserts the tracks right after the current track.
    pub fn enqueue_next(&self, tracks: Vec<Track>) {
        self.add(tracks, Place::Next);
    }
    /// Inserts the tracks at `at`, at the end if it is past it. Returns the
    /// number of the first new entry (`Queue::ids`), `None` without tracks.
    pub fn enqueue_at(&self, at: usize, tracks: Vec<Track>) -> Option<u32> {
        self.add(tracks, Place::At(at))
    }

    /// Synchronous state update (like set_volume): a caller reading the state
    /// right after (e.g. the answer of POST /api/queue/append) sees the tracks
    /// without waiting for the engine thread.
    /// Lock ordering: state → shuffle_order (#838 iter 3): the cycle
    /// adjustment happens inside the state critical section so an
    /// interleaved engine-thread removal cannot corrupt the permutation.
    fn add(&self, tracks: Vec<Track>, place: Place) -> Option<u32> {
        if tracks.is_empty() {
            return None;
        }
        let first = {
            let mut st = lock::write(&self.state);
            let mut order = lock::write(&self.shuffle_order);
            let mut late = lock::lock(&self.late);
            let again = (late.asked > late.done).then(|| tracks.clone());
            let first = insert(&mut st, &mut order, place, tracks);
            if let Some(tracks) = again {
                let asked = late.asked;
                late.added.push((asked, place, tracks, first));
            }
            first
        };
        self.send(Command::Enqueued);
        first
    }

    /// Sends a command that replaces the queue, or a part of it. What is added
    /// from now on stays after it.
    pub(super) fn send_replacing(&self, cmd: Command) {
        let mut late = lock::lock(&self.late);
        late.asked += 1;
        self.send(cmd);
    }
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;

    use auris_sources::SourcesManager;

    use super::*;

    fn track(name: &str) -> Track {
        Track::new(format!("src://dead/{name}"), "dead".into())
    }

    /// The queue once `act` is done, asked for while a sound card is opening.
    async fn queue_after(act: impl FnOnce(&PlayerEngine)) -> String {
        let sources = Arc::new(SourcesManager::new(vec![]).unwrap());
        let engine = PlayerEngine::start(sources, None, 0, false);
        {
            let _slow = lock::lock(&crate::output::DEVICE_ACCESS);
            engine.select_device(Some("no such card".into()));
            act(&engine);
        }
        engine.settled().await;
        names(&engine)
    }

    fn names(engine: &PlayerEngine) -> String {
        let st = engine.state();
        let names = st.queue.iter().map(|t| &t.uri["src://dead/".len()..]);
        names.collect::<Vec<_>>().join(" ")
    }

    #[tokio::test]
    async fn tracks_added_before_the_play_is_done_stay_1112() {
        let queue = queue_after(|e| {
            e.play_uri("src://dead/a");
            e.enqueue(track("b"));
            e.enqueue_next(vec![track("next")]);
            e.enqueue_all(vec![track("c"), track("d")]);
        });
        assert_eq!(queue.await, "a next b c d");
        let queue = queue_after(|e| {
            e.play_queue(vec![track("a"), track("b"), track("c")], 1);
            e.enqueue_next(vec![track("next")]);
            e.enqueue_at(0, vec![track("first")]);
        });
        assert_eq!(queue.await, "first a b next c");
    }

    /// Only what comes after the last replacement stays, once.
    #[tokio::test]
    async fn tracks_added_before_another_play_go_with_the_old_queue_1112() {
        let queue = queue_after(|e| {
            e.enqueue(track("old"));
            e.play_uri("src://dead/a");
            e.enqueue(track("b"));
            e.play_uri("src://dead/c");
            e.enqueue(track("d"));
        });
        assert_eq!(queue.await, "c d");
    }

    #[tokio::test]
    async fn tracks_added_after_a_clear_or_a_new_end_stay_1112() {
        let queue = queue_after(|e| {
            e.enqueue(track("old"));
            e.clear_queue();
            e.enqueue(track("a"));
        });
        assert_eq!(queue.await, "a");
        let queue = queue_after(|e| {
            e.play_queue(vec![track("a"), track("old")], 0);
            e.replace_upcoming(vec![track("b")]);
            e.enqueue(track("c"));
        });
        assert_eq!(queue.await, "a b c");
    }

    /// Before the track that plays, a track is in the part that stays.
    #[tokio::test]
    async fn a_track_added_before_the_current_one_is_there_once_1112() {
        let sources = Arc::new(SourcesManager::new(vec![]).unwrap());
        let engine = PlayerEngine::start(sources, None, 0, false);
        {
            let mut st = lock::write(&engine.state);
            st.queue = vec![track("a"), track("old")].into();
            st.queue_index = Some(0);
        }
        {
            let _slow = lock::lock(&crate::output::DEVICE_ACCESS);
            engine.select_device(Some("no such card".into()));
            engine.replace_upcoming(vec![track("b")]);
            engine.enqueue_at(0, vec![track("first")]);
            engine.enqueue(track("c"));
        }
        engine.settled().await;
        assert_eq!(names(&engine), "first a b c");
    }
}
