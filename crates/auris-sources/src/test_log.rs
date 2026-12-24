//! Test helper: what the current thread logs (#1039).

use std::io::Write;
use std::sync::{Arc, LazyLock, Mutex};

use auris_core::MutexExt;
use tracing::Dispatch;
use tracing::subscriber::{DefaultGuard, NoSubscriber};

/// A second subscriber, kept for the whole process. With a single one, tracing
/// asks only the thread that reaches a log line first whether it is wanted: a
/// neighbour test without a subscriber then turns that line off for every
/// thread, and a `TestLog` misses it. With two, tracing asks all of them.
static SECOND: LazyLock<Dispatch> = LazyLock::new(|| Dispatch::new(NoSubscriber::default()));

/// Keeps the log of this thread until it is dropped.
pub(crate) struct TestLog {
    text: Sink,
    _guard: DefaultGuard,
}

#[derive(Clone, Default)]
struct Sink(Arc<Mutex<Vec<u8>>>);

impl Write for Sink {
    fn write(&mut self, buf: &[u8]) -> std::io::Result<usize> {
        self.0.lock_or_recover().extend_from_slice(buf);
        Ok(buf.len())
    }
    fn flush(&mut self) -> std::io::Result<()> {
        Ok(())
    }
}

impl TestLog {
    pub(crate) fn start() -> Self {
        LazyLock::force(&SECOND);
        let text = Sink::default();
        let writer = text.clone();
        let log = tracing_subscriber::fmt()
            .with_env_filter("debug")
            .with_writer(move || writer.clone())
            .finish();
        TestLog {
            text,
            _guard: tracing::subscriber::set_default(log),
        }
    }

    pub(crate) fn text(&self) -> String {
        String::from_utf8_lossy(&self.text.0.lock_or_recover()).into_owned()
    }
}
