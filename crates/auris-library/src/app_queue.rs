//! Play queue of the Subsonic apps (#1086): one for the server, which has one
//! user.

use auris_core::{AppQueue, Result};

use crate::Library;
use crate::store::known;

impl Library {
    /// The saved queue, without the tracks that no longer exist.
    pub fn app_queue(&self) -> Option<AppQueue> {
        let mut queue = self.read_list(|v| {
            let Some(mut queue) = known(v.app_queue())? else {
                return Ok(None);
            };
            let mut ids = Vec::new();
            for id in queue.track_ids {
                if known(v.track(&id))?.is_some() {
                    ids.push(id);
                }
            }
            queue.track_ids = ids;
            Ok(Some(queue))
        })?;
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
        self.change(|c| Ok(c.set_app_queue(queue)?))
    }
}
