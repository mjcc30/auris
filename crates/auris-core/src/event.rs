//! Real-time events of the player.

use std::sync::Arc;

use crate::PlayerState;

/// What the player tells its listeners. An event can wait long in the channel,
/// behind a client that does not read: it never holds the tracks of the queue,
/// each listener takes them from the player when it needs them (#1023).
#[derive(Debug, Clone)]
pub enum WsEvent {
    /// The state changed, or its clock moved. Its `queue` has the number of the
    /// queue of that moment ([`crate::Queue::rev`]) and no tracks.
    State(Arc<PlayerState>),
    /// The queue was edited.
    Queue,
    Message {
        kind: String,
        message: String,
    },
}

impl WsEvent {
    pub fn state(mut state: PlayerState) -> Self {
        state.queue = state.queue.name_only();
        WsEvent::State(Arc::new(state))
    }
    pub fn message(kind: &str, message: &str) -> Self {
        WsEvent::Message {
            kind: kind.into(),
            message: message.into(),
        }
    }
}
