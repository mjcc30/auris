//! MPD server (Music Player Daemon, #80, #1096): dedicated TCP port (config
//! `mpd_port`, default 6600; switched by `settings.network.mpd_server` or
//! `mpd_port = 0`), so that MPD apps (M.A.L.P., MPDroid, Cantata…) drive Auris.
//! <https://mpd.readthedocs.io/en/stable/protocol.html>
//!
//! This folder only translates between the protocol and the engine and library.
//! What works and what does not is in `docs/en/API.md`.

mod commands;
mod conn;
mod covers;
mod database;
mod filter;
mod format;
mod idle;
mod playback;
mod playlists;
mod protocol;
mod queue;
mod server;

pub use server::MpdServer;

use crate::AppState;

/// Version of the protocol Auris speaks.
const MPD_VERSION: &str = "0.24.0";

/// Test helper: runs a command off-connection (no OK/ACK line).
pub async fn dispatch_for_test(state: &AppState, line: &str) -> (String, bool) {
    let mut out = format::Reply::default();
    let done = match protocol::split_line(line) {
        Ok((command, args)) => {
            let mut choices = commands::Choices::default();
            commands::dispatch(state, &mut choices, &command, &args, &mut out).await
        }
        Err(e) => Err(e),
    };
    (String::from_utf8_lossy(&out.0).into_owned(), done.is_ok())
}
