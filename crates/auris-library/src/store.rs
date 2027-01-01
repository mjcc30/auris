//! How the library asks its store (`auris-store`), whichever database is behind.

use auris_core::{AurisError, Result};
use auris_store::{Change, Store, StoreError, View};

use crate::Library;

/// Makes one change, all or nothing: `Ok` once it is on the disk. Inside `work`,
/// ask the change and not the library, which would be refused as `Busy`.
pub(crate) fn change<T, E: From<AurisError>>(
    store: &dyn Store,
    work: impl FnOnce(&mut dyn Change) -> std::result::Result<T, E>,
) -> std::result::Result<T, E> {
    waiting(|| {
        let mut change = store.change().map_err(AurisError::from)?;
        let done = work(&mut *change)?;
        change.commit().map_err(AurisError::from)?;
        Ok(done)
    })
}

/// A record asked for by its id, address or key. A damaged one is as good as
/// none: a scan makes it again.
pub(crate) fn known<T>(found: auris_store::Result<Option<T>>) -> auris_store::Result<Option<T>> {
    match found {
        Err(StoreError::Damaged(_)) => Ok(None),
        found => found,
    }
}

impl Library {
    /// What `read` finds, or nothing if the disk does not answer: a page shows
    /// what it can. As in `change`, `read` does not ask the library.
    pub(crate) fn read<T: Default>(
        &self,
        read: impl FnOnce(&dyn View) -> auris_store::Result<T>,
    ) -> T {
        found(self.store.view().and_then(|view| read(&*view)))
    }

    /// `read` for a whole list: the other readers do not wait for it.
    pub(crate) fn read_list<T: Default>(
        &self,
        read: impl FnOnce(&dyn View) -> auris_store::Result<T>,
    ) -> T {
        found(self.store.long_view().and_then(|view| read(&*view)))
    }

    /// `change`, for the errors of the library.
    pub(crate) fn change<T>(&self, work: impl FnOnce(&mut dyn Change) -> Result<T>) -> Result<T> {
        self.covers.change(work)
    }
}

fn found<T: Default>(read: auris_store::Result<T>) -> T {
    read.unwrap_or_else(|e| {
        tracing::warn!("library: not read: {e}");
        T::default()
    })
}

/// Runs what waits for the disk, or for another change. The other tasks of the
/// thread go on elsewhere, so a slow disk does not stop the web server.
pub(crate) fn waiting<T>(f: impl FnOnce() -> T) -> T {
    use tokio::runtime::{Handle, RuntimeFlavor};
    match Handle::try_current().map(|h| h.runtime_flavor()) {
        Ok(RuntimeFlavor::MultiThread) => tokio::task::block_in_place(f),
        _ => f(),
    }
}
