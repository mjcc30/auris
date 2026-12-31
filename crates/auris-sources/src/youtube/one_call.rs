//! One yt-dlp at a time for the tracks to play (#832): the search of a copy and
//! the extraction of a link. The lock is taken by the thread that runs yt-dlp,
//! which goes on when the opening it works for is given up (#1014).

use std::sync::{Mutex, MutexGuard};
use std::time::Duration;

use auris_core::{BrowseEntry, MutexExt, Result};

use super::search_sync;
use crate::manager::prepare::{WantedWhileHeld, cancel_flag, check_wanted};

/// Longest yt-dlp for one track, a search or a link (#1170): the next ones wait
/// for it, and so does the listener. It takes about 5 s on a Raspberry Pi. On a
/// silent network it would give its own reason, but only after 164 s: too long.
pub(super) const TRACK_LIMIT: Duration = Duration::from_secs(60);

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

#[cfg(test)]
mod tests {
    use std::time::{Duration, Instant};

    use super::super::run_ytdlp_inner;
    use super::*;
    use crate::test_script::write_script;

    /// A yt-dlp that hangs gives its place to the one of the next track.
    #[test]
    fn a_ytdlp_that_hangs_gives_its_place_1170() {
        let dir = std::env::temp_dir().join(format!("auris-hung-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&dir).unwrap();
        let tool = dir.join("yt-dlp.cmd");
        let body = if cfg!(windows) {
            "@echo off\r\nping -n 20 127.0.0.1 >nul\r\n"
        } else {
            "#!/bin/sh\nsleep 20\n"
        };
        write_script(&tool, body);
        let start = Instant::now();
        let hung = std::thread::spawn(move || {
            let _one_call = one_call();
            let path = || Ok(tool.display().to_string());
            run_ytdlp_inner(&["x"], Duration::from_secs(1), true, path, || {
                panic!("it is there: nothing to install")
            })
        });
        let error = hung.join().unwrap().unwrap_err().to_string();
        drop(one_call());
        let waited = start.elapsed();
        let _ = std::fs::remove_dir_all(dir);
        assert!(
            error.contains("n'a pas répondu à temps (yt-dlp arrêté après 1 s)"),
            "{error}"
        );
        assert!(
            waited < Duration::from_secs(10),
            "next one after {waited:?}"
        );
    }
}
