//! Play queue of the Subsonic apps (#1086): one for the server, which has one
//! user.

use auris_core::{AppQueue, Result};

use crate::{Library, TREE_APP_QUEUE, dec, enc, se};

const QUEUE_KEY: &str = "all";

impl Library {
    /// The saved queue, without the tracks that no longer exist.
    pub fn app_queue(&self) -> Option<AppQueue> {
        let saved = self.tree(TREE_APP_QUEUE).get(QUEUE_KEY).ok()??;
        let mut queue: AppQueue = dec(&saved).ok()?;
        queue.track_ids.retain(|id| self.track(id).is_some());
        if queue
            .current
            .as_ref()
            .is_some_and(|id| !queue.track_ids.contains(id))
        {
            queue.current = None;
            queue.position_ms = 0;
        }
        Some(queue)
    }

    /// Replaces the saved queue, or removes it.
    pub fn set_app_queue(&self, queue: Option<&AppQueue>) -> Result<()> {
        let tree = self.tree(TREE_APP_QUEUE);
        match queue {
            Some(queue) => tree.insert(QUEUE_KEY, enc(queue)?),
            None => tree.remove(QUEUE_KEY),
        }
        .map_err(se)?;
        Ok(())
    }
}
