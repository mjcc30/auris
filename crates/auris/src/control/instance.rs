//! Which server a command talks to: address, access token, service, log file.

use std::net::{IpAddr, Ipv4Addr, Ipv6Addr, SocketAddr};
use std::path::{Path, PathBuf};
use std::time::Duration;

use anyhow::{Context, Result, bail};
use serde::Deserialize;

use super::http::{self, Reply};
use super::systemd::{self, Unit};
use crate::cli::InstanceArgs;
use crate::config::{AppConfig, start_dir};

const PROBE_TIMEOUT: Duration = Duration::from_secs(5);

/// Address of the running server, in its data directory: without it, a port
/// just edited in config.toml would hide the server that has to reload it.
const ADDRESS_FILE: &str = "server.addr";

/// Records the address of this server for as long as it runs.
pub(crate) struct Listening(PathBuf);

impl Listening {
    pub(crate) fn record(data_dir: &Path, addr: SocketAddr) -> Self {
        let path = data_dir.join(ADDRESS_FILE);
        let addr = SocketAddr::new(reachable(addr.ip()), addr.port());
        if let Err(e) = std::fs::write(&path, addr.to_string()) {
            tracing::warn!("{}: {e}", path.display());
        }
        Listening(path)
    }

    fn read(data_dir: &Path) -> Option<SocketAddr> {
        let text = std::fs::read_to_string(data_dir.join(ADDRESS_FILE)).ok()?;
        text.trim().parse().ok()
    }
}

impl Drop for Listening {
    fn drop(&mut self) {
        let _ = std::fs::remove_file(&self.0);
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
    pub(super) log_file: PathBuf,
}

impl Instance {
    pub(super) fn find(args: &InstanceArgs) -> Self {
        Self::resolve(args, systemd::units())
    }

    /// The server started without a service.
    pub(super) fn by_hand(args: &InstanceArgs) -> Self {
        Self::resolve(args, Vec::new())
    }

    fn resolve(args: &InstanceArgs, units: Vec<Unit>) -> Self {
        let mut config = read_config(args.data_dir.clone());
        config.apply_env();
        let wanted = args
            .port
            .or_else(|| args.data_dir.is_some().then_some(config.port));
        let unit = select(units, wanted);
        let mut port = args.port;
        // a stopped service may stand next to a server started by hand
        if let Some(u) = unit.as_ref().filter(|u| u.active) {
            config = read_config(u.data_dir.clone());
            port = port.or(u.port);
        }
        let host = config.host.trim_matches(['[', ']']).parse();
        let configured = SocketAddr::new(
            reachable(host.unwrap_or(Ipv4Addr::UNSPECIFIED.into())),
            port.unwrap_or(config.port),
        );
        let recorded = Listening::read(&config.resolve_data_dir())
            .filter(|a| args.port.is_none_or(|p| p == a.port()));
        let mut addrs: Vec<SocketAddr> = recorded.into_iter().collect();
        if !addrs.contains(&configured) {
            addrs.push(configured);
        }
        Instance {
            addrs,
            token: args
                .token
                .clone()
                .or(config.settings.system.access_token)
                .filter(|t| !t.trim().is_empty()),
            unit,
            log_file: start_dir(args.data_dir.clone()).join("logs/auris.log"),
        }
    }

    pub(super) fn active_unit(&self) -> Option<&Unit> {
        self.unit.as_ref().filter(|u| u.active)
    }

    /// The server, if it answers.
    pub(super) fn running(&self) -> Option<Running> {
        self.addrs.iter().find_map(|addr| self.probe(*addr))
    }

    fn probe(&self, addr: SocketAddr) -> Option<Running> {
        let get = |path, token| http::request(addr, "GET", path, token, PROBE_TIMEOUT).ok();
        let reply = get("/api/system/info", self.token.as_deref())?;
        if reply.status == 401 {
            // public route: tells Auris from another program that wants a login
            let auth = get("/api/auth/status", None)?;
            let auris =
                auth.body["required"].is_boolean() && auth.body["authenticated"].is_boolean();
            return auris.then_some(Running { addr, info: None });
        }
        let info: Info = serde_json::from_value(reply.body).ok()?;
        (info.name == "Auris").then_some(Running {
            addr,
            info: Some(info),
        })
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
        accepted(reply)
    }
}

fn accepted(reply: Reply) -> Result<serde_json::Value> {
    let error = reply.body["error"].as_str().unwrap_or("no details");
    match reply.status {
        200 => Ok(reply.body),
        401 => bail!(
            "the server refused the access token: pass the one it runs with (--token or \
             AURIS_TOKEN), the previous one if it was just changed in config.toml"
        ),
        404 | 405 => bail!("this server is too old for this command: restart it once by hand"),
        status => bail!("{error} (HTTP {status})"),
    }
}

/// config.toml, or the defaults when it cannot be read: the server may still
/// be found, and says itself what is wrong with its file.
fn read_config(data_dir: Option<PathBuf>) -> AppConfig {
    let config = AppConfig::read(data_dir.clone()).unwrap_or_else(|e| {
        tracing::debug!("{e:#}");
        None
    });
    config.unwrap_or_else(|| AppConfig {
        location: data_dir,
        ..Default::default()
    })
}

/// The unit that serves port `wanted` (any when not asked for): a started one
/// first, then the system one. A command aimed at another port must never act
/// on the service.
fn select(units: Vec<Unit>, wanted: Option<u16>) -> Option<Unit> {
    let mut units: Vec<Unit> = units
        .into_iter()
        .filter(|u| {
            let port = || {
                u.port
                    .unwrap_or_else(|| read_config(u.data_dir.clone()).port)
            };
            wanted.is_none_or(|w| w == port())
        })
        .collect();
    units.sort_by_key(|u| !u.active); // stable: keeps system before user
    units.into_iter().next()
}

#[cfg(test)]
#[path = "instance_tests.rs"]
mod tests;
