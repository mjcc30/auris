//! The socket.io commands that change or start the queue (#1139). They run one
//! after the other: a folder is listed first, and what a client sends next must
//! not overtake it.

use std::future::Future;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};

use serde_json::Value;
use tokio::task::JoinHandle;

use auris_core::{MutexExt, contain_async};

use crate::AppState;
use crate::play::{add_for_app, play_for_app};

/// The commands of all sessions, in the order they came.
#[derive(Default)]
pub(super) struct Orders {
    last: Mutex<Option<JoinHandle<()>>>,
    halts: Arc<AtomicU64>,
}

impl Orders {
    /// `stop` or `pause`: what was sent before starts nothing any more.
    pub(super) fn halt(&self) {
        self.halts.fetch_add(1, Ordering::SeqCst);
    }

    /// Whether no `stop` or `pause` came since this call.
    fn wanted(&self) -> impl Fn() -> bool + Send + Sync + 'static {
        let halts = self.halts.clone();
        let then = halts.load(Ordering::SeqCst);
        move || halts.load(Ordering::SeqCst) == then
    }

    /// Runs `command` once those before it are done.
    fn then(&self, command: impl Future<Output = ()> + Send + 'static) {
        let mut last = self.last.lock_or_recover();
        let before = last.take();
        *last = Some(tokio::spawn(async move {
            if let Some(before) = before {
                let _ = before.await;
            }
            // a panic stops this command only (#1129)
            let _ = contain_async(command).await;
        }));
    }
}

/// Puts the command `name`, with its first argument, in line.
pub(super) fn order(s: &AppState, name: &str, arg: Option<&Value>) {
    let uri = arg.and_then(|a| a.get("uri")).and_then(Value::as_str);
    if uri == Some("") {
        return;
    }
    let index = arg.and_then(Value::as_u64).map(|i| i as usize);
    let (name, uri) = (name.to_string(), uri.map(str::to_string));
    let wanted = s.socketio.orders.wanted();
    let state = s.clone();
    s.socketio.orders.then(async move {
        let engine = &state.engine;
        match (name.as_str(), uri) {
            ("play" | "replaceAndPlay", Some(uri)) => {
                if let Err(e) = play_for_app(&state, &uri, wanted).await {
                    tracing::warn!("socket.io {}: {e}", auris_core::public_link(&uri));
                }
            }
            ("addToQueue", Some(uri)) => {
                if let Some(t) = state.library.get_by_uri(&uri) {
                    engine.enqueue(t);
                // socket.io only ever queued tracks of the library
                } else if auris_sources::is_src_uri(&uri)
                    && let Err(e) = add_for_app(&state, &uri).await
                {
                    tracing::warn!("socket.io {}: {e}", auris_core::public_link(&uri));
                }
            }
            ("play", None) if wanted() => match index {
                Some(i) => engine.play_queue_index(i),
                None => engine.resume(),
            },
            ("resume", _) if wanted() => engine.resume(),
            ("playQueueIndex", _) if wanted() => {
                if let Some(i) = index {
                    engine.play_queue_index(i);
                }
            }
            ("removeFromQueue", _) => {
                if let Some(i) = index {
                    engine.remove_queue_item(i);
                }
            }
            ("clearQueue", _) => engine.clear_queue(),
            _ => {}
        }
    });
}
