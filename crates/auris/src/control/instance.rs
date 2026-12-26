//! Which server a command talks to: address, access token, service, log file.

use std::net::{IpAddr, Ipv4Addr, Ipv6Addr, SocketAddr, TcpStream};
use std::path::{Path, PathBuf};
use std::time::Duration;

use anyhow::{Context, Result, bail};
use serde::Deserialize;

use super::http::{self, Reply};
use super::logs;
use super::process;
use super::systemd::{self, Unit};
use crate::cli::InstanceArgs;
use crate::config::{AppConfig, start_dir};

const PROBE_TIMEOUT: Duration = Duration::from_secs(5);

/// Address and pid of the running server, next to its config.toml: without it,
/// a port just edited there would hide the server that has to reload it.
const ADDRESS_FILE: &str = "server.addr";

/// Records the address of this server for as long as it runs.
pub(crate) struct Listening {
    path: PathBuf,
    text: String,
}

impl Listening {
    pub(crate) fn record(dir: &Path, addr: SocketAddr) -> Self {
        let path = dir.join(ADDRESS_FILE);
        let addr = SocketAddr::new(reachable(addr.ip()), addr.port());
        let text = format!("{addr} {}", std::process::id());
        if let Err(e) = std::fs::write(&path, &text) {
            tracing::warn!("{}: {e}", path.display());
        }
        Listening { path, text }
    }

    /// `None` when the server that wrote it was killed: another one may have
    /// taken its port since.
    fn read(dir: &Path) -> Option<SocketAddr> {
        let text = std::fs::read_to_string(dir.join(ADDRESS_FILE)).ok()?;
        let (addr, pid) = text.trim().split_once(' ')?;
        let addr = addr.parse().ok()?;
        process::is_alive(pid.parse().ok()?).then_some(addr)
    }
}

impl Drop for Listening {
    fn drop(&mut self) {
        // the next server may already have written its own
        if std::fs::read_to_string(&self.path).is_ok_and(|t| t == self.text) {
            let _ = std::fs::remove_file(&self.path);
        }
    }
}

/// Address to reach, from this machine, a server that listens on `ip`.
fn reachable(ip: IpAddr) -> IpAddr {
    match ip {
        IpAddr::V4(ip) if ip.is_unspecified() => Ipv4Addr::LOCALHOST.into(),
        IpAddr::V6(ip) if ip.is_unspecified() => Ipv6Addr::LOCALHOST.into(),
        ip => ip,
    }
}

#[derive(Debug, Deserialize)]
pub(super) struct Info {
    pub(super) name: String,
    #[serde(default)]
    pub(super) version: String,
    #[serde(default)]
    pub(super) git: String,
    #[serde(default)]
    pub(super) uptime_secs: i64,
}

/// A server that answered.
#[derive(Debug)]
pub(super) struct Running {
    pub(super) addr: SocketAddr,
    /// `None` when it wants another access token.
    pub(super) info: Option<Info>,
}

pub(super) struct Instance {
    /// Where to look for the server, in order.
    addrs: Vec<SocketAddr>,
    token: Option<String>,
    /// The service this server is, or would be started as.
    pub(super) unit: Option<Unit>,
    /// Directory of its config.toml and logs.
    dir: PathBuf,
}

impl Instance {
    pub(super) fn find(args: &InstanceArgs) -> Self {
        Self::resolve(args, systemd::units())
    }

    /// The server started without a service.
    pub(super) fn by_hand(args: &InstanceArgs) -> Self {
        Self::resolve(args, Vec::new())
    }

    pub(super) fn resolve(args: &InstanceArgs, units: Vec<Unit>) -> Self {
        let unit = select(units, args);
        // a stopped service may stand next to a server started by hand
        let active = unit.as_ref().filter(|u| u.active);
        let dir = active.map_or_else(|| start_dir(args.data_dir.clone()), Unit::dir);
        let mut config = read_config(&dir);
        if active.is_none() {
            config.apply_env();
        }
        let mut addrs: Vec<SocketAddr> = Listening::read(&dir)
            .filter(|a| args.port.is_none_or(|p| p == a.port()))
            .into_iter()
            .collect();
        // --data-dir alone names one server: what answers on the configured
        // port may be the one of another directory
        if args.data_dir.is_none() || args.port.is_some() {
            let host = config.host.trim_matches(['[', ']']).parse();
            let port = args.port.or(active.and_then(|u| u.port));
            let configured = SocketAddr::new(
                reachable(host.unwrap_or(Ipv4Addr::UNSPECIFIED.into())),
                port.unwrap_or(config.port),
            );
            if !addrs.contains(&configured) {
                addrs.push(configured);
            }
        }
        Instance {
            addrs,
            token: args
                .token
                .clone()
                .or(config.settings.system.access_token)
                .filter(|t| !t.trim().is_empty()),
            unit,
            dir,
        }
    }

    /// The unit whose journal holds the log: a server started by hand next to
    /// a stopped service writes to its file.
    pub(super) fn journal(&self) -> Option<&Unit> {
        let unit = self.unit.as_ref()?;
        (unit.active || self.running().is_none()).then_some(unit)
    }

    pub(super) fn log_file(&self) -> PathBuf {
        logs::path_in(&self.dir)
    }

    /// What to tell when [`Self::running`] finds nothing.
    pub(super) fn not_running(&self) -> String {
        if self.addrs.is_empty() {
            let dir = self.dir.display();
            return format!("auris is not running: no server recorded in {dir}");
        }
        "auris is not running".into()
    }

    /// Fails when the server at `addr` could not start again on its
    /// config.toml. One that runs on another directory is not checked: only
    /// itself knows where its file is.
    pub(super) fn check_config(&self, addr: SocketAddr) -> Result<()> {
        if Listening::read(&self.dir) != Some(addr) {
            return Ok(());
        }
        match AppConfig::read(Some(self.dir.clone()))? {
            Some(config) => config.validate(),
            None => Ok(()), // written again with the defaults
        }
    }

    pub(super) fn active_unit(&self) -> Option<&Unit> {
        self.unit.as_ref().filter(|u| u.active)
    }

    /// The server, if it answers.
    pub(super) fn running(&self) -> Option<Running> {
        self.addrs
            .iter()
            .find_map(|addr| probe(*addr, self.token.as_deref()))
    }

    /// The port to start on, when something listens there. Ask only once
    /// [`Self::running`] found no Auris. On Windows the server would start all
    /// the same, next to a program on 127.0.0.1 that gets all its requests.
    pub(super) fn port_in_use(&self) -> Option<u16> {
        let addr = self.addrs.last()?;
        // this machine answers at once; a closed port can take Windows 2 s
        TcpStream::connect_timeout(addr, Duration::from_millis(200))
            .is_ok()
            .then_some(addr.port())
    }

    /// Sends a control request and returns the JSON body of its reply.
    pub(super) fn post(
        &self,
        addr: SocketAddr,
        path: &str,
        timeout: Duration,
    ) -> Result<serde_json::Value> {
        let reply = http::request(addr, "POST", path, self.token.as_deref(), timeout)
            .with_context(|| format!("no reply from http://{addr}{path}"))?;
        accepted(reply, addr)
    }
}

/// `true` when an Auris answers at `addr`, protected or not. No token is sent:
/// what listens there may be another program.
pub(crate) fn is_auris(addr: SocketAddr) -> bool {
    probe(addr, None).is_some()
}

/// The server at `addr`, if it is an Auris.
fn probe(addr: SocketAddr, token: Option<&str>) -> Option<Running> {
    let get = |path, token| http::request(addr, "GET", path, token, PROBE_TIMEOUT).ok();
    let reply = get("/api/system/info", token)?;
    if reply.status == 401 {
        // public route: tells Auris from another program that wants a login
        let auth = get("/api/auth/status", None)?;
        let auris = auth.body["required"].is_boolean() && auth.body["authenticated"].is_boolean();
        return auris.then_some(Running { addr, info: None });
    }
    let info: Info = serde_json::from_value(reply.body).ok()?;
    (info.name == "Auris").then_some(Running {
        addr,
        info: Some(info),
    })
}

fn accepted(reply: Reply, addr: SocketAddr) -> Result<serde_json::Value> {
    let error = reply.body["error"].as_str().unwrap_or("no details");
    match reply.status {
        200 => Ok(reply.body),
        401 => bail!(
            "the server refused the access token: pass the one it runs with (--token or \
             AURIS_TOKEN), the previous one if it was just changed in config.toml"
        ),
        403 if !addr.ip().is_loopback() => bail!(
            "the server listens on {} only, and takes this command on a loopback address: \
             it has to listen on 127.0.0.1 or 0.0.0.0 (`host` in config.toml, --host or \
             AURIS_HOST)",
            addr.ip()
        ),
        404 | 405 => bail!("this server is too old for this command: restart it once by hand"),
        status => bail!("{error} (HTTP {status})"),
    }
}

/// config.toml, or the defaults when it cannot be read: the server may still
/// be found, and says itself what is wrong with its file.
fn read_config(dir: &Path) -> AppConfig {
    let config = AppConfig::read(Some(dir.to_path_buf())).unwrap_or_else(|e| {
        tracing::debug!("{e:#}");
        None
    });
    config.unwrap_or_default()
}

/// The unit `args` names (any when they name none): a started one first, then
/// the system one. A command aimed at another port or data directory must
/// never act on the service.
fn select(units: Vec<Unit>, args: &InstanceArgs) -> Option<Unit> {
    let mut units: Vec<Unit> = units
        .into_iter()
        .filter(|u| {
            let port = || u.port.unwrap_or_else(|| read_config(&u.dir()).port);
            args.data_dir.as_ref().is_none_or(|d| same_dir(d, &u.dir()))
                && args.port.is_none_or(|p| p == port())
        })
        .collect();
    units.sort_by_key(|u| !u.active); // stable: keeps system before user
    units.into_iter().next()
}

/// `true` for two ways to write the same directory, which may not exist.
fn same_dir(a: &Path, b: &Path) -> bool {
    let full = |p: &Path| {
        std::fs::canonicalize(p)
            .or_else(|_| std::path::absolute(p))
            .unwrap_or_else(|_| p.to_path_buf())
    };
    full(a) == full(b)
}

#[cfg(test)]
#[path = "instance_tests.rs"]
mod tests;
