//! Remote access through Tailscale (#850), read-only: Auris never runs
//! `tailscale` with a write command. This module turns the JSON printed by
//! `tailscale status --json` and `tailscale serve status --json` into a state
//! and the exact commands the user has to run on this machine (pure logic, no
//! I/O: the caller launches the binary and passes the raw output).

use serde::{Deserialize, Serialize};
use serde_json::Value;

/// HTTPS ports `tailscale serve` accepts, in order of preference.
pub const SERVE_HTTPS_PORTS: [u16; 3] = [443, 8443, 10000];

/// Where the user stands on the way to an HTTPS address for Auris.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum RemoteState {
    /// No `tailscale` binary found.
    NotInstalled,
    /// Installed but not connected (daemon stopped, logged out, …).
    Stopped,
    /// Connected, but nothing published to Auris yet.
    NotPublished,
    /// A `tailscale serve` handler points to Auris.
    Ready,
}

/// One step of the setup, with the exact text to run or open.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct RemoteCommand {
    /// `install` | `up` | `serve`.
    pub id: String,
    /// The command line (for `install`, the download page).
    pub command: String,
    /// The step is already satisfied on this machine.
    pub done: bool,
}

/// Security facts shown next to the setup (filled by the caller).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct RemoteSecurity {
    /// An access token is configured (otherwise every device of the tailnet
    /// reaches the API without authentication).
    pub token_configured: bool,
    /// Auris sits behind a TLS reverse proxy (`system.behind_tls_proxy`).
    pub behind_tls_proxy: bool,
}

/// Response of `GET /api/remote-access`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct RemoteAccess {
    pub state: RemoteState,
    /// Address to open, only when `state` is `ready`.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub url: Option<String>,
    pub commands: Vec<RemoteCommand>,
    /// HTTPS port of the `tailscale serve` command (443, else 8443, 10000).
    pub https_port: u16,
    pub auris_port: u16,
    pub security: RemoteSecurity,
}

const DOWNLOAD_URL: &str = "https://tailscale.com/download";

/// Computes the remote-access state.
///
/// * `status`: output of `tailscale status --json`; `None` when the binary is
///   absent, `Some("")` (or any non-JSON text) when it is installed but failed
///   (daemon not running).
/// * `serve`: output of `tailscale serve status --json`; `None` or empty when
///   nothing is published or the command failed.
pub fn analyze(
    status: Option<&str>,
    serve: Option<&str>,
    auris_port: u16,
    security: RemoteSecurity,
) -> RemoteAccess {
    let Some(status) = status else {
        return build(RemoteState::NotInstalled, None, 443, auris_port, security);
    };
    let status: Value = serde_json::from_str(status).unwrap_or(Value::Null);
    if status.get("BackendState").and_then(Value::as_str) != Some("Running") {
        return build(RemoteState::Stopped, None, 443, auris_port, security);
    }
    let serve: Value = serve
        .and_then(|s| serde_json::from_str(s).ok())
        .unwrap_or(Value::Null);
    if let Some((host, port)) = auris_publication(&serve, auris_port) {
        let url = if port == 443 {
            format!("https://{host}")
        } else {
            format!("https://{host}:{port}")
        };
        return build(RemoteState::Ready, Some(url), port, auris_port, security);
    }
    let used = used_ports(&serve);
    let port = SERVE_HTTPS_PORTS
        .iter()
        .copied()
        .find(|p| !used.contains(p))
        .unwrap_or(SERVE_HTTPS_PORTS[2]);
    build(RemoteState::NotPublished, None, port, auris_port, security)
}

fn build(
    state: RemoteState,
    url: Option<String>,
    https_port: u16,
    auris_port: u16,
    security: RemoteSecurity,
) -> RemoteAccess {
    let step = |id: &str, command: String, done: bool| RemoteCommand {
        id: id.into(),
        command,
        done,
    };
    let installed = state != RemoteState::NotInstalled;
    let running = matches!(state, RemoteState::NotPublished | RemoteState::Ready);
    RemoteAccess {
        state,
        url,
        commands: vec![
            step("install", DOWNLOAD_URL.into(), installed),
            step("up", "tailscale up".into(), running),
            step(
                "serve",
                format!("tailscale serve --bg --https={https_port} http://127.0.0.1:{auris_port}"),
                state == RemoteState::Ready,
            ),
        ],
        https_port,
        auris_port,
        security,
    }
}

/// Host and HTTPS port of the first `Web` entry whose handler proxies to Auris.
fn auris_publication(serve: &Value, auris_port: u16) -> Option<(String, u16)> {
    let web = serve.get("Web")?.as_object()?;
    web.iter().find_map(|(key, entry)| {
        let (host, port) = split_host_port(key)?;
        let to_auris = entry
            .get("Handlers")?
            .as_object()?
            .values()
            .filter_map(|h| h.get("Proxy")?.as_str())
            .any(|p| proxies_to_loopback(p, auris_port));
        // A listener declared without HTTPS in `TCP` serves plain HTTP: not ready.
        let tls = serve
            .get("TCP")
            .and_then(|t| t.get(port.to_string()))
            .is_none_or(|t| t.get("HTTPS").and_then(Value::as_bool) == Some(true));
        (to_auris && tls).then(|| (host.to_string(), port))
    })
}

/// Ports already taken by another publication (`TCP` listeners and `Web` keys).
fn used_ports(serve: &Value) -> Vec<u16> {
    let tcp = serve
        .get("TCP")
        .and_then(Value::as_object)
        .into_iter()
        .flatten()
        .filter_map(|(p, _)| p.parse().ok());
    let web = serve
        .get("Web")
        .and_then(Value::as_object)
        .into_iter()
        .flatten()
        .filter_map(|(k, _)| split_host_port(k).map(|(_, p)| p));
    tcp.chain(web).collect()
}

fn split_host_port(s: &str) -> Option<(&str, u16)> {
    let (host, port) = s.rsplit_once(':')?;
    Some((host.trim_end_matches('.'), port.parse().ok()?)).filter(|(h, _)| !h.is_empty())
}

/// `http://127.0.0.1:8080`, `localhost:8080`, `http://[::1]:8080/x` or a bare
/// port all point to the local port `port`.
fn proxies_to_loopback(proxy: &str, port: u16) -> bool {
    let rest = proxy.split_once("://").map_or(proxy, |(_, r)| r);
    let authority = rest.split('/').next().unwrap_or("");
    if let Ok(p) = authority.parse::<u16>() {
        return p == port;
    }
    let Some((host, p)) = authority.rsplit_once(':') else {
        return false;
    };
    let host = host.trim_start_matches('[').trim_end_matches(']');
    matches!(host, "127.0.0.1" | "localhost" | "::1") && p.parse() == Ok(port)
}

#[cfg(test)]
mod tests;
