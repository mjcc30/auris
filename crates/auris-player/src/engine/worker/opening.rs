//! The opening of a track, given up when the track is stopped (#1014).

use std::future::Future;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

use auris_core::{AurisError, Result};
use tokio::sync::Notify;

use super::STOP_JOIN_TIMEOUT;

/// Shared by a worker and its handle.
#[derive(Default)]
pub(in crate::engine) struct Opening {
    given_up: Notify,
    done: AtomicBool,
}

impl Opening {
    /// Told before the worker waits, it still counts.
    pub(super) fn give_up(&self) {
        self.given_up.notify_one();
    }

    pub(super) fn done(&self) {
        self.done.store(true, Ordering::SeqCst);
    }

    /// Runs `opening` to its end, or drops it once it is given up: what it has
    /// moved to another thread learns it that way.
    pub(super) async fn run<T>(&self, opening: impl Future<Output = Result<T>>) -> Result<T> {
        tokio::select! {
            biased;
            _ = self.given_up.notified() => Err(AurisError::other("ouverture abandonnée")),
            opened = opening => opened,
        }
    }

    /// How long Stop waits for the worker. One that opens its track plays
    /// nothing: only a sound card that it was taking is worth a short wait.
    pub(super) fn stop_limit(&self) -> Duration {
        if self.done.load(Ordering::SeqCst) {
            STOP_JOIN_TIMEOUT
        } else {
            Duration::from_millis(100)
        }
    }
}
