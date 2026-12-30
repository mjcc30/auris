//! Replacement of the whole source list (config reload, #896).

use std::sync::Arc;

use auris_core::{Result, RwLockExt, Source};

use super::{SourcesManager, check_spotify_unique, last_wins};
use crate::SourceBackend;

impl SourcesManager {
    /// Puts `backend` in place of the one of a declared source: a test stands
    /// a fake service in for one whose address is fixed in the code.
    #[doc(hidden)]
    pub fn set_backend(&self, id: &str, backend: Arc<dyn SourceBackend>) {
        self.backends
            .write_or_recover()
            .insert(id.to_string(), backend);
    }

    /// Replaces the source list by `new`, in its order. A source that did not
    /// change keeps its backend, and with it its sessions and connections.
    /// Nothing changes when one of them is rejected. Returns the ids that were
    /// added, changed or removed.
    pub fn replace_all(&self, new: Vec<Source>) -> Result<Vec<String>> {
        let new = last_wins(new);
        let old = self.list();
        let mut built = Vec::new();
        for source in new.iter().filter(|s| !old.contains(s)) {
            check_spotify_unique(&new, source)?;
            built.push((source.id.clone(), self.build_backend(source)?));
        }
        let mut touched: Vec<String> = built.iter().map(|(id, _)| id.clone()).collect();
        touched.extend(
            old.into_iter()
                .map(|s| s.id)
                .filter(|id| !new.iter().any(|s| s.id == *id)),
        );
        // the list first, for `require_backend`
        *self.sources.write_or_recover() = new;
        {
            let mut backends = self.backends.write_or_recover();
            backends.retain(|id, _| !touched.contains(id));
            backends.extend(built);
        }
        for id in &touched {
            self.forget_listings(id);
        }
        Ok(touched)
    }
}
