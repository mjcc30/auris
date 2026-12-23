//! Supervision of a rootless `tailscaled` managed by Auris (#886).
//!
//! On a headless server (RPi) no system daemon runs: the configure flow of
//! the remote-access panel failed because the CLI only saw the default
//! socket. Auris therefore starts its own `tailscaled` with fixed argv
//! (userspace networking, state and socket under `<data_dir>/tailscale`),
//! passes that socket to every CLI invocation, restarts it with a bounded
//! backoff after a crash and stops it with Auris. A system daemon answering
//! on the default socket always wins: Auris never starts a second daemon.

use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use auris_core::{AurisError, MutexExt, Result};
use tokio::process::{Child, Command};
use tokio::sync::mpsc;
use tokio::task::JoinHandle;

/// A probe of the CLI must stay short: a local socket answers in ms.
const PROBE_TIMEOUT: Duration = Duration::from_secs(2);
/// Killing the supervised daemon on stop is bounded.
const STOP_TIMEOUT: Duration = Duration::from_secs(5);
/// Crash restarts: at most this many, with a doubling backoff.
const MAX_RESTARTS: u32 = 5;
const BACKOFF_BASE: Duration = Duration::from_secs(1);
const BACKOFF_MAX: Duration = Duration::from_secs(60);

/// Socket of the managed daemon: `<data_dir>/tailscale/tailscaled.sock`.
pub fn socket_path(data_dir: &Path) -> PathBuf {
    statedir(data_dir).join("tailscaled.sock")
}

/// State dir of the managed daemon: `<data_dir>/tailscale`.
pub fn statedir(data_dir: &Path) -> PathBuf {
    data_dir.join("tailscale")
}

/// True when the managed daemon has state on disk (configured through Auris
/// at least once): it is restarted at boot (#886).
pub fn managed_state_exists(data_dir: &Path) -> bool {
    statedir(data_dir).is_dir()
}

/// Fixed argv of the managed `tailscaled`: userspace networking, state and
/// socket inside the data dir. No shell, no user input (#886).
pub fn daemon_args(data_dir: &Path) -> Vec<String> {
    vec![
        "--tun=userspace-networking".into(),
        format!("--statedir={}", statedir(data_dir).display()),
        format!("--socket={}", socket_path(data_dir).display()),
    ]
}

/// `--socket=<managed>` for the CLI invocations (#886). A global flag of the
/// `tailscale` CLI: it must come BEFORE the subcommand (#893), and the single
/// token keeps the path attached to its flag.
fn socket_args_for(data_dir: &Path) -> Vec<String> {
    vec![format!("--socket={}", socket_path(data_dir).display())]
}

/// Which daemon the CLI must talk to.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Mode {
    /// No decision yet: CLI calls use the default socket.
    Unsettled,
    /// A system daemon answers on the default socket; never start ours.
    Default,
    /// The Auris-managed daemon (started or adopted) answers on our socket.
    Managed,
}

struct Inner {
    mode: Mode,
    cmd: Option<mpsc::Sender<()>>,
    monitor: Option<JoinHandle<()>>,
    restarts: u32,
}

/// Supervises the rootless `tailscaled` of one data dir (#886).
pub struct TailscaleDaemon {
    data_dir: PathBuf,
    inner: Arc<Mutex<Inner>>,
    /// Serializes `ensure_started` / `stop` so two concurrent requests can
    /// never spawn two daemons.
    op: Arc<tokio::sync::Mutex<()>>,
    /// HTTPS address `tailscale serve` publishes Auris at, as last read: the
    /// port 80 redirect needs it on each request (#940).
    published: Mutex<Option<String>>,
    max_restarts: u32,
    backoff_base: Duration,
}

impl TailscaleDaemon {
    pub fn new(data_dir: PathBuf) -> Self {
        Self {
            data_dir,
            inner: Arc::new(Mutex::new(Inner {
                mode: Mode::Unsettled,
                cmd: None,
                monitor: None,
                restarts: 0,
            })),
            op: Arc::new(tokio::sync::Mutex::new(())),
            published: Mutex::new(None),
            max_restarts: MAX_RESTARTS,
            backoff_base: BACKOFF_BASE,
        }
    }

    #[cfg(test)]
    fn with_limits(data_dir: PathBuf, max_restarts: u32, backoff_base: Duration) -> Self {
        Self {
            max_restarts,
            backoff_base,
            ..Self::new(data_dir)
        }
    }

    /// Address last given to [`Self::set_published_url`] (#940).
    pub fn published_url(&self) -> Option<String> {
        self.published.lock_or_recover().clone()
    }

    pub fn set_published_url(&self, url: Option<String>) {
        *self.published.lock_or_recover() = url;
    }

    fn mode(&self) -> Mode {
        self.inner.lock_or_recover().mode
    }

    /// `--socket <managed>` for every CLI invocation once the managed daemon
    /// is the one in use; empty otherwise (#886).
    pub fn socket_args(&self) -> Vec<String> {
        if matches!(self.mode(), Mode::Managed) {
            socket_args_for(&self.data_dir)
        } else {
            Vec::new()
        }
    }

    /// Settles which daemon the CLI must talk to and starts the managed
    /// `tailscaled` when none answers. Idempotent and serialized (#886).
    pub async fn ensure_started(&self, cli: &[String], daemon: &[String]) -> Result<()> {
        let _guard = self.op.lock().await;
        {
            let g = self.inner.lock_or_recover();
            if g.monitor.as_ref().is_some_and(|h| !h.is_finished()) {
                // Running, or restarting after a crash: nothing to do.
                return Ok(());
            }
        }
        // A system daemon answering on the default socket wins: never start
        // a second daemon (#886). Re-probed on every call: it may come or go.
        if probe(cli, &[], PROBE_TIMEOUT).await {
            self.inner.lock_or_recover().mode = Mode::Default;
            tracing::info!(
                "tailscale: system daemon on the default socket, managed one not started"
            );
            return Ok(());
        }
        // A managed daemon already answers on our socket (orphan of a
        // previous Auris run, e.g. after an update restart): adopt it.
        if probe(cli, &socket_args_for(&self.data_dir), PROBE_TIMEOUT).await {
            let mut g = self.inner.lock_or_recover();
            g.mode = Mode::Managed;
            g.cmd = None;
            g.monitor = None;
            tracing::info!(
                "tailscale: managed daemon already running on {}",
                socket_path(&self.data_dir).display()
            );
            return Ok(());
        }
        // No daemon anywhere: start the managed tailscaled and watch it.
        std::fs::create_dir_all(statedir(&self.data_dir))
            .map_err(|e| AurisError::Storage(format!("creating the tailscaled statedir: {e}")))?;
        let child = spawn_first(daemon, &self.data_dir)?;
        let (tx, rx) = mpsc::channel(1);
        let inner = self.inner.clone();
        let data_dir = self.data_dir.clone();
        let daemon = daemon.to_vec();
        let max_restarts = self.max_restarts;
        let backoff_base = self.backoff_base;
        let handle = tokio::spawn(async move {
            monitor(
                data_dir,
                daemon,
                child,
                inner,
                rx,
                max_restarts,
                backoff_base,
            )
            .await;
        });
        let mut g = self.inner.lock_or_recover();
        g.mode = Mode::Managed;
        g.cmd = Some(tx);
        g.monitor = Some(handle);
        g.restarts = 0;
        Ok(())
    }

    /// Stops the supervised daemon, if any (#886). A daemon we adopted (not
    /// started by us) is left running: Auris cannot kill what it does not own.
    pub async fn stop(&self) {
        let _guard = self.op.lock().await;
        let (tx, handle) = {
            let mut g = self.inner.lock_or_recover();
            g.mode = Mode::Unsettled;
            (g.cmd.take(), g.monitor.take())
        };
        if let Some(tx) = tx {
            let _ = tx.try_send(());
        }
        if let Some(h) = handle {
            let _ = tokio::time::timeout(STOP_TIMEOUT, h).await;
        }
    }
}

/// True when a daemon answers `status --json` through one of the CLI
/// candidates, with the global `socket` flag first (empty = default socket).
async fn probe(cli: &[String], socket: &[String], timeout: Duration) -> bool {
    for bin in cli {
        let mut cmd = Command::new(bin);
        cmd.args(socket)
            .arg("status")
            .arg("--json")
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .kill_on_drop(true);
        #[cfg(windows)]
        cmd.creation_flags(0x0800_0000); // CREATE_NO_WINDOW
        let Ok(child) = cmd.spawn() else {
            continue;
        };
        let Ok(Ok(out)) = tokio::time::timeout(timeout, child.wait_with_output()).await else {
            continue;
        };
        if !out.status.success() {
            continue;
        }
        if serde_json::from_str::<serde_json::Value>(&String::from_utf8_lossy(&out.stdout)).is_ok()
        {
            return true;
        }
    }
    false
}

/// Spawns the managed `tailscaled` on the first candidate that starts, with
/// the fixed argv (#886). Explicit error when none can start.
fn spawn_first(daemon: &[String], data_dir: &Path) -> Result<Child> {
    let args = daemon_args(data_dir);
    let mut errors = Vec::new();
    for bin in daemon {
        let mut cmd = Command::new(bin);
        cmd.args(&args)
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::inherit())
            .kill_on_drop(true);
        #[cfg(windows)]
        cmd.creation_flags(0x0800_0000); // CREATE_NO_WINDOW
        match cmd.spawn() {
            Ok(child) => {
                tracing::info!("tailscaled started: {bin} ({})", args.join(" "));
                return Ok(child);
            }
            Err(e) => errors.push(format!("{bin}: {e}")),
        }
    }
    Err(AurisError::other(format!(
        "no tailscaled binary could be started ({}) — install Tailscale from the Remote access panel",
        errors.join("; ")
    )))
}

/// Doubling backoff, capped: base, 2x, 4x… up to BACKOFF_MAX.
fn backoff(base: Duration, restart: u32) -> Duration {
    let shift = restart.saturating_sub(1).min(6);
    (base * 2u32.pow(shift)).min(BACKOFF_MAX)
}

/// Forgets the monitor handle and the stop channel; the mode is left as is.
fn clear_monitor(inner: &Arc<Mutex<Inner>>) {
    let mut g = inner.lock_or_recover();
    g.cmd = None;
    g.monitor = None;
}

/// Watches the supervised `tailscaled`: restarts it with a bounded backoff
/// after a crash, kills it on stop (#886).
async fn monitor(
    data_dir: PathBuf,
    daemon: Vec<String>,
    mut child: Child,
    inner: Arc<Mutex<Inner>>,
    mut cmd: mpsc::Receiver<()>,
    max_restarts: u32,
    backoff_base: Duration,
) {
    let mut restarts = 0u32;
    loop {
        let exit;
        tokio::select! {
            status = child.wait() => {
                exit = status.map_or_else(|e| format!("wait failed: {e}"), |s| s.to_string());
            }
            _ = cmd.recv() => {
                let _ = child.kill().await;
                clear_monitor(&inner);
                tracing::info!("tailscaled stopped with Auris");
                return;
            }
        }
        restarts += 1;
        inner.lock_or_recover().restarts = restarts;
        if restarts > max_restarts {
            tracing::error!(
                "tailscaled exited {restarts} times (last: {exit}), giving up until the next explicit start"
            );
            clear_monitor(&inner);
            return;
        }
        let delay = backoff(backoff_base, restarts);
        tracing::warn!(
            "tailscaled exited ({exit}), restart {restarts}/{max_restarts} in {delay:?}"
        );
        tokio::select! {
            _ = tokio::time::sleep(delay) => {}
            _ = cmd.recv() => {
                clear_monitor(&inner);
                return;
            }
        }
        match spawn_first(&daemon, &data_dir) {
            Ok(c) => child = c,
            Err(e) => {
                tracing::error!("tailscaled restart failed: {e}");
                clear_monitor(&inner);
                return;
            }
        }
    }
}

#[cfg(test)]
mod tests;
