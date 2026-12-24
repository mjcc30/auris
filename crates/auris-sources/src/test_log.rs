//! Test helper: what the current thread logs (#1039).

use std::io::Write;
use std::sync::{Arc, Mutex};

use auris_core::MutexExt;
use tracing::subscriber::DefaultGuard;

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
