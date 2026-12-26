//! What changed in the library, for whoever waits for a change (#1096).

use std::sync::Arc;

use tokio::sync::watch;

/// Counters that only grow: two readings tell what changed between them.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct LibraryChanges {
    /// Tracks were scanned, added or removed.
    pub database: u64,
    /// A stored playlist was created, edited or removed.
    pub playlists: u64,
    /// Odd while a scan runs.
    pub scans: u64,
}

#[derive(Clone, Default)]
pub(crate) struct Changes(Arc<watch::Sender<LibraryChanges>>);

impl Changes {
    pub(crate) fn database(&self) {
        self.0.send_modify(|c| c.database += 1);
    }

    pub(crate) fn playlists(&self) {
        self.0.send_modify(|c| c.playlists += 1);
    }

    /// A scan starts.
    pub(crate) fn scan_started(&self) {
        self.0.send_modify(|c| c.scans += 1);
    }

    /// The scan ended, with what it changed.
    pub(crate) fn scan_ended(&self) {
        self.0.send_modify(|c| {
            c.scans += 1;
            c.database += 1;
        });
    }

    pub(crate) fn watch(&self) -> watch::Receiver<LibraryChanges> {
        self.0.subscribe()
    }
}

impl crate::Library {
    /// Told of every change from this call on.
    pub fn changes(&self) -> watch::Receiver<LibraryChanges> {
        self.changes.watch()
    }
}
