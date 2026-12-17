//! MPD server (Music Player Daemon), v1 subset (#80): dedicated TCP port
//! (config `mpd_port`, default 6600, 0 = disabled), line-by-line protocol
//! MPD 0.24 style — so third-party MPD clients (Cantata, Mpdroid, mconnectHD,
//! MALP…) drive Auris.
//!
//! - Connection: `OK MPD 0.24.0` greeting, then one command per line;
//!   response = `key: value` pairs terminated by `OK`, or `ACK [code@0] {cmd} msg`.
//! - Commands: ping, close, commands, notcommands, tagtypes, urlhandlers, status,
//!   currentsong, stats, play `[pos]`, playid, pause `[0|1]`, stop, next, previous,
//!   seek, seekid, setvol, volume, repeat, random, single, consume, clear, add, addid,
//!   delete, deleteid, playlistinfo, plchanges, listplaylists, listplaylistinfo, load,
//!   lsinfo, list, find, search, outputs, enableoutput, disableoutput, idle, noidle.
//! - `idle` answers `OK` immediately in v1 (no event push).

mod commands;
mod format;
mod playback;

use tokio::io::{AsyncBufReadExt, AsyncReadExt, AsyncWriteExt, BufReader};
use tokio::net::TcpListener;

use crate::AppState;

const MPD_VERSION: &str = "0.24.0";
/// Maximum bytes accepted for a single MPD command line (64 KiB).
const MAX_LINE_BYTES: usize = 64 * 1024;

/// Starts the MPD listening loop on `addr` (blocks until process shutdown).
pub async fn serve(state: AppState, addr: std::net::SocketAddr) -> anyhow::Result<()> {
    let listener = TcpListener::bind(addr).await?;
    tracing::info!("serveur MPD: {addr}");
    loop {
        let (sock, peer) = listener.accept().await?;
        let st = state.clone();
        tokio::spawn(async move {
            if let Err(e) = handle_conn(sock, st).await {
                tracing::debug!("mpd {peer}: {e}");
            }
        });
    }
}

async fn handle_conn(sock: tokio::net::TcpStream, state: AppState) -> anyhow::Result<()> {
    let (rd, mut wr) = sock.into_split();
    let mut reader = BufReader::new(rd);
    let mut authenticated = false;
    let mut buf = String::new();
    wr.write_all(format!("OK MPD {MPD_VERSION}\n").as_bytes())
        .await?;
    loop {
        buf.clear();
        let n = (&mut reader)
            .take((MAX_LINE_BYTES + 1) as u64)
            .read_line(&mut buf)
            .await?;
        if n == 0 || n > MAX_LINE_BYTES {
            break;
        }
        let line = buf.trim_end();
        if line.is_empty() {
            continue;
        }
        let (cmd, args) = parse_command(line);
        let mut out = String::new();
        let close = cmd == "close";
        let res = match cmd.as_str() {
            "password" => {
                let r = check_password(&state, &args);
                authenticated = r.is_ok();
                r
            }
            "close" => Ok(()),
            _ if !authenticated && crate::auth::configured_token(&state).is_some() => {
                Err(format::err(4, "authentification requise"))
            }
            _ => commands::dispatch(&state, &cmd, &args, &mut out).await,
        };
        match res {
            Ok(()) => out.push_str("OK\n"),
            Err((code, msg)) => {
                out.push_str(&format!("ACK [{code}@0] {{{cmd}}} {msg}\n"));
            }
        }
        wr.write_all(out.as_bytes()).await?;
        if close {
            break;
        }
    }
    Ok(())
}

fn check_password(state: &AppState, args: &[String]) -> format::CmdResult {
    let given = format::arg(args, 0)?;
    match crate::auth::configured_token(state) {
        None => Ok(()),
        Some(want) if crate::auth::constant_time_eq(given, &want) => Ok(()),
        Some(_) => Err(format::err(3, "mot de passe incorrect")),
    }
}

/// Splits an MPD command line into (command, args), handling
/// quoted arguments (`play "my track.flac"`).
fn parse_command(line: &str) -> (String, Vec<String>) {
    let mut tokens = Vec::new();
    let mut cur = String::new();
    let mut in_quote = false;
    let mut has = false;
    for c in line.chars() {
        match c {
            '"' => {
                in_quote = !in_quote;
                has = true;
            }
            c if c.is_whitespace() && !in_quote => {
                if has {
                    tokens.push(std::mem::take(&mut cur));
                    has = false;
                }
            }
            c => {
                cur.push(c);
                has = true;
            }
        }
    }
    if has {
        tokens.push(cur);
    }
    let cmd = tokens.first().cloned().unwrap_or_default().to_lowercase();
    (cmd, tokens.into_iter().skip(1).collect())
}

/// Test helper: runs a command off-connection (no OK/ACK prefix).
pub async fn dispatch_for_test(state: &AppState, line: &str) -> (String, bool) {
    let (cmd, args) = parse_command(line);
    let mut out = String::new();
    let ok = commands::dispatch(state, &cmd, &args, &mut out)
        .await
        .is_ok();
    (out, ok)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parse_command_guillemets() {
        let (cmd, args) = parse_command("add \"Ma piste.flac\" extra");
        assert_eq!(cmd, "add");
        assert_eq!(args, vec!["Ma piste.flac".to_string(), "extra".to_string()]);
        let (cmd, args) = parse_command("PLAY 3");
        assert_eq!(cmd, "play");
        assert_eq!(args, vec!["3".to_string()]);
    }
}
