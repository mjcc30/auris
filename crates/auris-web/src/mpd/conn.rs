//! One client: its lines, lists of commands, password and `idle`. What a client
//! can make the server hold is bounded.

use std::io;
use std::time::Duration;

use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::TcpStream;
use tokio::net::tcp::{OwnedReadHalf, OwnedWriteHalf};
use tokio::sync::watch;
use tokio::time::timeout;

use super::MPD_VERSION;
use super::commands::dispatch;
use super::format::{Reply, TagMask};
use super::idle::{Counters, SUBSYSTEMS};
use super::protocol::{Ack, CmdResult, Code, ack, bad, split_line};
use crate::AppState;

/// Longest line, its end included.
const MAX_LINE_BYTES: usize = 64 * 1024;
/// Largest list of commands, as MPD by default.
const MAX_LIST_BYTES: usize = 2 * 1024 * 1024;
const MAX_LIST_COMMANDS: usize = 16_384;
/// Answers are sent in pieces of about this size.
const PIECE_BYTES: usize = 64 * 1024;
/// A client that neither waits nor speaks for this long is let go, and one that
/// does not read its answers.
const PATIENCE: Duration = Duration::from_secs(60);

struct Lines {
    socket: OwnedReadHalf,
    /// Bytes read and not yet given.
    held: Vec<u8>,
}

impl Lines {
    /// Next line, `None` at the end. Stopped half-way, it loses nothing.
    async fn next(&mut self) -> io::Result<Option<String>> {
        let mut searched = 0;
        loop {
            if let Some(end) = self.held[searched..].iter().position(|&b| b == b'\n') {
                let rest = self.held.split_off(searched + end + 1);
                let line = std::mem::replace(&mut self.held, rest);
                if line.len() > MAX_LINE_BYTES {
                    break;
                }
                let line = String::from_utf8_lossy(&line);
                return Ok(Some(line.trim_end_matches(['\n', '\r']).to_string()));
            }
            searched = self.held.len();
            if searched > MAX_LINE_BYTES {
                break;
            }
            self.held.reserve(4096);
            if self.socket.read_buf(&mut self.held).await? == 0 {
                return Ok(None);
            }
        }
        Err(io::Error::new(io::ErrorKind::InvalidData, "line too long"))
    }
}

/// What the server remembers of a client.
struct Session {
    state: AppState,
    authenticated: bool,
    tags: TagMask,
}

impl Session {
    fn may(&self, command: &str) -> CmdResult {
        if self.authenticated || crate::auth::configured_token(&self.state).is_none() {
            return Ok(());
        }
        let message = format!("you don't have permission for \"{command}\"");
        Err(ack(Code::Permission, message))
    }

    fn password(&mut self, args: &[String]) -> CmdResult {
        let [given] = args else {
            return Err(bad("wrong number of arguments for \"password\""));
        };
        let right = match crate::auth::configured_token(&self.state) {
            Some(wanted) => crate::auth::constant_time_eq(given, &wanted),
            None => true,
        };
        self.authenticated = right;
        match right {
            true => Ok(()),
            false => Err(ack(Code::Password, "incorrect password")),
        }
    }

    /// Runs one command; a refusal comes with the name of the command.
    async fn run(&mut self, line: &str, out: &mut Reply) -> Result<(), (Ack, String)> {
        let (command, args) = match split_line(line) {
            Ok(words) => words,
            Err(e) => return Err((e, first_word(line))),
        };
        let done = match command.as_str() {
            "password" => self.password(&args),
            _ => match self.may(&command) {
                Ok(()) => dispatch(&self.state, &mut self.tags, &command, &args, out).await,
                refused => refused,
            },
        };
        done.map_err(|e| (e, command))
    }
}

fn first_word(line: &str) -> String {
    let word = line.split_whitespace().next().unwrap_or_default();
    word.to_ascii_lowercase()
}

struct Conn {
    lines: Lines,
    socket: OwnedWriteHalf,
    session: Session,
    counters: watch::Receiver<Counters>,
    /// The counters as the client was last told.
    told: Counters,
}

impl Conn {
    async fn send(&mut self, text: &str) -> io::Result<()> {
        // by pieces: a large answer on a slow network is not a silent client
        for piece in text.as_bytes().chunks(PIECE_BYTES) {
            match timeout(PATIENCE, self.socket.write_all(piece)).await {
                Ok(written) => written?,
                Err(_) => return Err(io::ErrorKind::TimedOut.into()),
            }
        }
        Ok(())
    }

    /// Next line of a client that owes one; `None` ends the connection.
    async fn line(&mut self) -> io::Result<Option<String>> {
        match timeout(PATIENCE, self.lines.next()).await {
            Ok(line) => line,
            Err(_) => Ok(None),
        }
    }

    async fn serve(&mut self) -> io::Result<()> {
        self.send(&format!("OK MPD {MPD_VERSION}\n")).await?;
        while let Some(line) = self.line().await? {
            // as MPD: no command starts like this, but a request that a web page
            // makes a browser send does, and its body could hold commands
            if line.starts_with(|c: char| !c.is_ascii_lowercase()) {
                break;
            }
            let open = match first_word(&line).as_str() {
                // MPD says nothing outside `idle`: the wait it ends is over
                "" | "noidle" => true,
                "close" => false,
                "idle" => self.idle(&line).await?,
                "command_list_begin" => self.list(false).await?,
                "command_list_ok_begin" => self.list(true).await?,
                _ => {
                    let mut out = Reply::default();
                    match self.session.run(&line, &mut out).await {
                        Ok(()) => out.0.push_str("OK\n"),
                        Err((e, command)) => out.0.push_str(&e.line(0, &command)),
                    }
                    self.send(&out.0).await?;
                    true
                }
            };
            if !open {
                break;
            }
        }
        Ok(())
    }

    /// Reads a list up to its end, then runs it up to its first error. Whether
    /// the connection stays open.
    async fn list(&mut self, each_ok: bool) -> io::Result<bool> {
        let mut commands = Vec::new();
        let mut bytes = 0;
        loop {
            let Some(line) = self.line().await? else {
                return Ok(false);
            };
            if line.trim() == "command_list_end" {
                break;
            }
            bytes += line.len() + 1;
            if bytes > MAX_LIST_BYTES || commands.len() >= MAX_LIST_COMMANDS {
                return Ok(false);
            }
            commands.push(line);
        }
        let mut out = Reply::default();
        for (rank, line) in commands.iter().enumerate() {
            // a long list leaves room for the web page and the other clients
            tokio::task::yield_now().await;
            let done = match first_word(line).as_str() {
                "close" => return Ok(false),
                word @ ("idle" | "noidle" | "command_list_begin" | "command_list_ok_begin") => {
                    Err((bad("not allowed in a command list"), word.to_string()))
                }
                _ => self.session.run(line, &mut out).await,
            };
            if let Err((e, command)) = done {
                out.0.push_str(&e.line(rank, &command));
                self.send(&out.0).await?;
                return Ok(true);
            }
            if each_ok {
                out.0.push_str("list_OK\n");
            }
            if out.0.len() >= PIECE_BYTES {
                self.send(&out.0).await?;
                out.0.clear();
            }
        }
        out.0.push_str("OK\n");
        self.send(&out.0).await?;
        Ok(true)
    }

    /// Waits for a change in the subsystems of `line` (all without one), or for
    /// `noidle`. Whether the connection stays open.
    async fn idle(&mut self, line: &str) -> io::Result<bool> {
        let wanted = split_line(line).and_then(|(_, names)| {
            self.session.may("idle")?;
            subsystems(&names)
        });
        let wanted = match wanted {
            Ok(wanted) => wanted,
            Err(e) => {
                self.send(&e.line(0, "idle")).await?;
                return Ok(true);
            }
        };
        loop {
            let now = *self.counters.borrow_and_update();
            let mut out = Reply::default();
            for (i, name) in SUBSYSTEMS.iter().enumerate() {
                if wanted[i] && now[i] != self.told[i] {
                    self.told[i] = now[i];
                    out.pair("changed", name);
                }
            }
            if !out.0.is_empty() {
                out.0.push_str("OK\n");
                self.send(&out.0).await?;
                return Ok(true);
            }
            tokio::select! {
                changed = self.counters.changed() => {
                    if changed.is_err() {
                        return Ok(false);
                    }
                }
                // any other word than `noidle` ends the connection
                line = self.lines.next() => {
                    if line?.as_deref().map(str::trim) != Some("noidle") {
                        return Ok(false);
                    }
                    self.send("OK\n").await?;
                    return Ok(true);
                }
            }
        }
    }
}

/// Which subsystems are asked for; all without a name. MPD has more than Auris
/// tells about: they never change.
fn subsystems(names: &[String]) -> CmdResult<[bool; SUBSYSTEMS.len()]> {
    const SILENT: [&str; 6] = [
        "partition",
        "sticker",
        "subscription",
        "message",
        "neighbor",
        "mount",
    ];
    let mut wanted = [names.is_empty(); SUBSYSTEMS.len()];
    for name in names {
        match SUBSYSTEMS.iter().position(|s| s.eq_ignore_ascii_case(name)) {
            Some(i) => wanted[i] = true,
            None if SILENT.iter().any(|s| s.eq_ignore_ascii_case(name)) => {}
            None => return Err(bad(format!("Unrecognised idle event: {name}"))),
        }
    }
    Ok(wanted)
}

pub(super) async fn serve(
    socket: TcpStream,
    state: AppState,
    counters: watch::Receiver<Counters>,
) -> io::Result<()> {
    let (read, write) = socket.into_split();
    let told = *counters.borrow();
    let mut conn = Conn {
        lines: Lines {
            socket: read,
            held: Vec::new(),
        },
        socket: write,
        session: Session {
            state,
            authenticated: false,
            tags: TagMask::default(),
        },
        counters,
        told,
    };
    conn.serve().await
}
