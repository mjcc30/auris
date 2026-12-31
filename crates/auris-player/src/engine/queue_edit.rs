//! Edits of the queue made on the engine thread, and how to wait for them.
//!
//! Lock ordering: state → shuffle_order (#838 iter 3), the second inside the
//! critical section of the first, so that queue and cycle stay together.

use std::ops::Range;
use std::time::Duration;

use auris_core::{RepeatMode, Track};

use super::{Command, Engine, PlayerEngine, lock};
use crate::queue;
use crate::shuffle::{XorShift, fisher_yates};

/// The same tracks in another order.
#[derive(Debug, Clone)]
pub enum Reorder {
    /// Moves the entries of `range` together, the first one to place `to`.
    Move {
        range: Range<usize>,
        to: usize,
    },
    Swap(usize, usize),
    /// Mixes the entries of a range. The track that plays comes first, so that
    /// all the others are still to come.
    Shuffle(Range<usize>),
}

impl Reorder {
    /// For each place, the entry that comes there. `None` when a place is not
    /// in the queue.
    fn order(self, len: usize, current: Option<usize>, rng: &mut XorShift) -> Option<Vec<usize>> {
        let inside = |r: &Range<usize>| r.start <= r.end && r.end <= len;
        let mut order: Vec<usize> = (0..len).collect();
        match self {
            Reorder::Move { range, to } => {
                if !inside(&range) || to > len - range.len() {
                    return None;
                }
                let moved: Vec<usize> = order.drain(range).collect();
                order.splice(to..to, moved);
            }
            Reorder::Swap(a, b) => {
                if a.max(b) >= len {
                    return None;
                }
                order.swap(a, b);
            }
            Reorder::Shuffle(range) => {
                if !inside(&range) {
                    return None;
                }
                let part = &mut order[range];
                fisher_yates(part, rng);
                if let Some(at) = part.iter().position(|&i| Some(i) == current) {
                    part.swap(0, at);
                }
            }
        }
        Some(order)
    }
}

impl Engine {
    pub(super) fn clear_queue(&mut self) {
        self.stop_playback();
        {
            let mut st = lock::write(&self.state);
            st.queue.empty();
            let mut order = lock::write(&self.shuffle_order);
            *order = None;
            self.add_late(&mut st, &mut order);
        }
        self.publish_queue();
    }

    pub(super) fn replace_upcoming(&mut self, tracks: Vec<Track>) {
        {
            let mut st = lock::write(&self.state);
            let kept = match st.queue_index {
                Some(idx) if idx < st.queue.len() => {
                    let end = st.queue.len();
                    st.queue.remove(idx + 1..end);
                    st.queue.insert(idx + 1, tracks);
                    Some(idx)
                }
                _ => {
                    st.queue = tracks.into();
                    st.queue_index = Some(0);
                    None
                }
            };
            let new_len = st.queue.len();
            // the shuffle cycle keeps the tracks still in the kept head
            // and appends the new ones (#838); a wholesale replacement
            // starts a fresh cycle
            let mut guard = lock::write(&self.shuffle_order);
            match kept {
                Some(idx) => {
                    if let Some(o) = guard.as_mut() {
                        o.on_replace_upcoming(idx, new_len);
                    }
                }
                None => *guard = None,
            }
            self.add_late(&mut st, &mut guard);
        }
        self.publish_queue();
    }

    pub(super) fn remove_queue_items(&mut self, range: Range<usize>) {
        {
            let mut st = lock::write(&self.state);
            let range = range.start..range.end.min(st.queue.len());
            if !range.is_empty() {
                st.queue.remove(range.clone());
                st.queue_index = match st.queue_index {
                    Some(i) if range.contains(&i) => None,
                    Some(i) if i >= range.end => Some(i - range.len()),
                    i => i,
                };
                // the cycle drops the removed tracks, later indices shift (#838)
                if let Some(o) = lock::write(&self.shuffle_order).as_mut() {
                    o.on_remove(range, st.queue_index);
                }
            }
        }
        self.publish_queue();
        self.publish();
    }

    pub(super) fn reorder_queue(&mut self, how: Reorder) {
        {
            let mut st = lock::write(&self.state);
            let Some(order) = how.order(st.queue.len(), st.queue_index, &mut self.rng) else {
                return;
            };
            st.queue.reorder(&order);
            st.queue_index = st
                .queue_index
                .and_then(|i| order.iter().position(|&old| old == i));
            // the cycle remaps the queue indices, positions stay (#838)
            if let Some(o) = lock::write(&self.shuffle_order).as_mut() {
                o.on_reorder(&order, st.queue_index);
            }
        }
        self.publish_queue();
        self.publish();
    }
}

impl PlayerEngine {
    pub fn remove_queue_item(&self, i: usize) {
        self.remove_queue_items(i..i + 1);
    }
    /// Removes the entries of `range`, cut at the end of the queue.
    pub fn remove_queue_items(&self, range: Range<usize>) {
        self.send(Command::RemoveQueueItems(range));
    }
    /// Moves the track `from` to position `to` in the queue.
    pub fn move_queue_item(&self, from: usize, to: usize) {
        let range = from..from + 1;
        self.reorder_queue(Reorder::Move { range, to });
    }
    /// Nothing happens when a place is not in the queue.
    pub fn reorder_queue(&self, how: Reorder) {
        self.send(Command::ReorderQueue(how));
    }

    /// Place of the track that follows the current one by itself, as far as it
    /// is known: `None` when nothing follows, and in shuffle until the order of
    /// the cycle is drawn.
    pub fn following_index(&self) -> Option<usize> {
        let st = lock::read(&self.state);
        let index = st.queue_index?;
        if st.repeat == RepeatMode::One {
            return Some(index);
        }
        if !st.stop_after.is_no() {
            return None;
        }
        if st.shuffle && st.queue.len() > 1 {
            return lock::read(&self.shuffle_order).as_ref()?.peek_next();
        }
        queue::next_index(st.queue.len(), Some(index), st.repeat)
    }

    /// Waits until the commands already sent are done: a client that sends
    /// `clear`, `add`, `play` one after the other must find each one done. Gives
    /// up after 5 s, for an engine held by a sound card that does not answer.
    pub async fn settled(&self) {
        let (done, wait) = tokio::sync::oneshot::channel();
        self.send(Command::Settled(done));
        let _ = tokio::time::timeout(Duration::from_secs(5), wait).await;
    }
}

#[cfg(test)]
#[path = "queue_edit_tests.rs"]
mod tests;
