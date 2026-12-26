//! Edits of the queue made on the engine thread.
//!
//! Lock ordering: state → shuffle_order (#838 iter 3), the second inside the
//! critical section of the first, so that queue and cycle stay together.

use auris_core::Track;

use super::{Engine, lock};

impl Engine {
    pub(super) fn clear_queue(&mut self) {
        self.stop_playback();
        {
            let mut st = lock::write(&self.state);
            st.queue.empty();
            *lock::write(&self.shuffle_order) = None;
        }
        self.publish_queue();
    }

    pub(super) fn replace_upcoming(&mut self, tracks: Vec<Track>) {
        {
            let mut st = lock::write(&self.state);
            let kept = match st.queue_index {
                Some(idx) if idx < st.queue.len() => {
                    st.queue.truncate(idx + 1);
                    st.queue.extend(tracks);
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
        }
        self.publish_queue();
    }

    pub(super) fn remove_queue_item(&mut self, i: usize) {
        {
            let mut st = lock::write(&self.state);
            if i < st.queue.len() {
                st.queue.remove(i);
                if let Some(qi) = st.queue_index {
                    if qi == i {
                        st.queue_index = None;
                    } else if qi > i {
                        st.queue_index = Some(qi - 1);
                    }
                }
            }
            // the cycle drops the removed track, later indices shift (#838)
            if let Some(o) = lock::write(&self.shuffle_order).as_mut() {
                o.on_remove(i, st.queue_index);
            }
        }
        self.publish_queue();
        self.publish();
    }

    pub(super) fn move_queue_item(&mut self, from: usize, to: usize) {
        {
            let mut st = lock::write(&self.state);
            let mut moved = false;
            if from < st.queue.len() && to < st.queue.len() && from != to {
                let t = st.queue.remove(from);
                st.queue.insert(to, t);
                if let Some(qi) = st.queue_index {
                    st.queue_index = Some(if qi == from {
                        to
                    } else if from < qi && to >= qi {
                        qi - 1
                    } else if from > qi && to <= qi {
                        qi + 1
                    } else {
                        qi
                    });
                }
                moved = true;
            }
            // the cycle remaps the queue indices, positions stay (#838)
            if moved && let Some(o) = lock::write(&self.shuffle_order).as_mut() {
                o.on_move(from, to, st.queue_index);
            }
        }
        self.publish_queue();
        self.publish();
    }
}
