//! One yt-dlp at a time for the tracks to play (#832): the search of a copy and
//! the extraction of a link. The lock is taken by the thread that runs yt-dlp,
//! which goes on when the opening it works for is given up (#1014).

use std::sync::{Mutex, MutexGuard};

use auris_core::{BrowseEntry, MutexExt, Result};

use super::search_sync;
use crate::manager::prepare::{WantedWhileHeld, cancel_flag, check_wanted};

/// The last search given up while it ran, and what it found: (source, text).
type GivenUp = Option<((String, String), Vec<BrowseEntry>)>;

static ONE_CALL: Mutex<GivenUp> = Mutex::new(None);

/// Waits for the yt-dlp that runs; held until the next one may start.
pub(super) fn one_call() -> MutexGuard<'static, GivenUp> {
    ONE_CALL.lock_or_recover()
}

/// Web search of a copy to play. Given up while it waits, it never starts;
/// given up while it runs, it answers for the next opening of the same track.
pub(crate) async fn search_copy(source_id: String, query: String) -> Result<Vec<BrowseEntry>> {
    let held = WantedWhileHeld::default();
    let (given_up, cancelled) = (held.0.clone(), cancel_flag());
    crate::blocking(move || {
        let search = (source_id, query);
        let mut last = one_call();
        // taken, not read: a copy that no longer plays is searched again
        let found = match last.take_if(|(of, _)| *of == search) {
            Some((_, found)) => found,
            None => {
                check_wanted(&given_up)?;
                check_wanted(&cancelled)?;
                search_sync(&search.0, &search.1, false)?
            }
        };
        if check_wanted(&given_up).is_err() {
            *last = Some((search, found.clone()));
        }
        Ok(found)
    })
    .await?
}
