//! Remote access through Tailscale (#850), read-only: Auris never runs
//! `tailscale` with a write command. This module turns the JSON printed by
//! `tailscale status --json` and `tailscale serve status --json` into a state
//! and the exact commands the user has to run on this machine (pure logic, no
//! I/O: the caller launches the binary and passes the raw output).

use serde::{Deserialize, Serialize};
use serde_json::Value;

mod http_redirect;
pub use http_redirect::{
    HttpPort, REDIRECT_PATH, auris_serve_flags, http_port, redirect_location, redirect_target,
};

/// HTTPS ports `tailscale serve` accepts, in order of preference.
pub const SERVE_HTTPS_PORTS: [u16; 3] = [443, 8443, 10000];

/// Shown instead of the `serve` command, and returned by the action (#963).
pub const NO_FREE_HTTPS_PORT: &str = "ports 443, 8443 and 10000 are all used by other programs of this machine: free one of them, then try again";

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
    /// HTTPS port of the `tailscale serve` command (443, else 8443, 10000);
    /// absent when all three are taken.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub https_port: Option<u16>,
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
/// * `https_port`: port to publish on, `None` when all are taken. Unused once
///   Auris is published: its own port is shown.
pub fn analyze(
    status: Option<&str>,
    serve: Option<&str>,
    auris_port: u16,
    security: RemoteSecurity,
    https_port: Option<u16>,
) -> RemoteAccess {
    let missing = |state| build(state, None, https_port, auris_port, security);
    let Some(status) = status else {
        return missing(RemoteState::NotInstalled);
    };
    let status: Value = serde_json::from_str(status).unwrap_or(Value::Null);
    if status.get("BackendState").and_then(Value::as_str) != Some("Running") {
        return missing(RemoteState::Stopped);
    }
    let serve = parse_serve(serve);
    if let Some(Publication { host, port, .. }) = publications(&serve, auris_port).next() {
        let url = if port == 443 {
            format!("https://{host}")
        } else {
            format!("https://{host}:{port}")
        };
        let (state, port) = (RemoteState::Ready, Some(port));
        return build(state, Some(url), port, auris_port, security);
    }
    missing(RemoteState::NotPublished)
}

/// Ports of `SERVE_HTTPS_PORTS` without a `tailscale serve` entry, best first,
/// from the raw `tailscale serve status --json` output (absent or unparseable
/// output means nothing is published yet). A program of the machine may still
/// listen on them: the caller checks (#963).
pub fn free_https_ports(serve: Option<&str>) -> Vec<u16> {
    let used = used_ports(&parse_serve(serve));
    let mut ports = SERVE_HTTPS_PORTS.to_vec();
    ports.retain(|p| !used.contains(p));
    ports
}

/// Port whose `/` already leads to Auris: publishing again keeps it (#963).
pub fn published_https_port(serve: Option<&str>, auris_port: u16) -> Option<u16> {
    let serve = parse_serve(serve);
    publications(&serve, auris_port)
        .find(|p| p.at_root)
        .map(|p| p.port)
}

/// Absent or unparseable output reads as an empty configuration.
fn parse_serve(serve: Option<&str>) -> Value {
    serve
        .and_then(|s| serde_json::from_str(s).ok())
        .unwrap_or(Value::Null)
}

fn build(
    state: RemoteState,
    url: Option<String>,
    https_port: Option<u16>,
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
    let serve = https_port.map_or_else(
        || format!("# {NO_FREE_HTTPS_PORT}"),
        |p| format!("tailscale serve --bg --https={p} http://127.0.0.1:{auris_port}"),
    );
    RemoteAccess {
        state,
        url,
        commands: vec![
            step("install", DOWNLOAD_URL.into(), installed),
            step("up", "tailscale up".into(), running),
            step("serve", serve, state == RemoteState::Ready),
        ],
        https_port,
        auris_port,
        security,
    }
}

/// A `Web` entry with a handler that proxies to Auris over HTTPS.
struct Publication<'a> {
    host: &'a str,
    port: u16,
    /// The handler is the one of `/`.
    at_root: bool,
}

fn publications(serve: &Value, auris_port: u16) -> impl Iterator<Item = Publication<'_>> {
    let web = serve.get("Web").and_then(Value::as_object);
    web.into_iter().flatten().filter_map(move |(key, entry)| {
        let (host, port) = split_host_port(key)?;
        let handlers = entry.get("Handlers")?.as_object()?;
        let to_auris = |h: &Value| {
            h.get("Proxy")
                .and_then(Value::as_str)
                .is_some_and(|p| proxies_to_loopback(p, auris_port))
        };
        // A listener declared without HTTPS in `TCP` serves plain HTTP: not ready.
        let tls = serve
            .get("TCP")
            .and_then(|t| t.get(port.to_string()))
            .is_none_or(|t| t.get("HTTPS").and_then(Value::as_bool) == Some(true));
        (tls && handlers.values().any(to_auris)).then(|| Publication {
            host,
            port,
            at_root: handlers.get("/").is_some_and(to_auris),
        })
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

// #874 — managed Tailscale install from the UI (same pattern as yt-dlp #200):
// pure helpers and the models shared by auris-sources (logic) and auris-web
// (transport). No I/O here.

/// Base URL of the official stable static tarballs (#874).
pub const PKGS_STABLE: &str = "https://pkgs.tailscale.com/stable/";

/// Go-style arch of the static tarball for a Rust (OS, arch) pair.
/// Only Linux ships static tarballs; Windows and macOS install through
/// their own installers, so the managed install refuses them.
pub fn tarball_arch(os: &str, arch: &str) -> Option<&'static str> {
    if os != "linux" {
        return None;
    }
    Some(match arch {
        "x86_64" => "amd64",
        "aarch64" => "arm64",
        "arm" => "arm",
        "x86" => "x86",
        "powerpc64" => "ppc64le",
        "s390x" => "s390x",
        "riscv64" => "riscv64",
        _ => return None,
    })
}

/// File name of a stable static tarball, e.g. `tailscale_1.106.7_amd64.tgz`.
pub fn tarball_name(version: &str, arch: &str) -> String {
    format!("tailscale_{version}_{arch}.tgz")
}

/// Latest version announced by the stable listing page: the version of the
/// first `tailscale_X.Y.Z_<arch>.tgz` link (the default page shows the
/// latest release only).
pub fn latest_version_from_listing(html: &str) -> Option<String> {
    let mut rest = html;
    while let Some(i) = rest.find("tailscale_") {
        rest = &rest[i + "tailscale_".len()..];
        if let Some(v) = version_prefix(rest) {
            return Some(v);
        }
    }
    None
}

/// `X.Y.Z_<arch>.tgz` at the start of `s` → the version `X.Y.Z`.
fn version_prefix(s: &str) -> Option<String> {
    let (version, after) = s.split_once('_')?;
    let mut parts = version.split('.');
    let valid = parts.clone().count() == 3
        && parts.all(|p| !p.is_empty() && p.chars().all(|c| c.is_ascii_digit()));
    if !valid {
        return None;
    }
    let arch = after.split(".tgz").next()?;
    (!arch.is_empty() && arch.chars().all(|c| c.is_ascii_alphanumeric()))
        .then(|| version.to_string())
}

/// First 64-hex-digit token of a `.sha256` response (bare digest or a
/// coreutils `<hex>  <name>` line).
pub fn sha256_from_text(text: &str) -> Option<String> {
    text.split_whitespace().find_map(|tok| {
        (tok.len() == 64 && tok.chars().all(|c| c.is_ascii_hexdigit())).then(|| tok.to_string())
    })
}

/// Login URL printed by `tailscale up` on a headless machine
/// (`https://login.tailscale.com/a/...`), surrounded by whitespace,
/// quotes or punctuation.
pub fn login_url_from_output(output: &str) -> Option<String> {
    output.split_whitespace().find_map(|tok| {
        let tok = tok.trim_matches(|c| matches!(c, '"' | '\'' | '(' | ')' | '.' | ','));
        tok.starts_with("https://login.tailscale.com/a/")
            .then(|| tok.to_string())
    })
}

/// Binary carried by a static tarball member path: `tailscale` or
/// `tailscaled` (the systemd unit and docs are ignored).
pub fn binary_member_name(path: &str) -> Option<&'static str> {
    match path.rsplit('/').next()? {
        "tailscale" => Some("tailscale"),
        "tailscaled" => Some("tailscaled"),
        _ => None,
    }
}

/// Status of the Tailscale binary Auris can use (#874) — response of
/// `GET /api/remote-access/tailscale/status`.
#[derive(Debug, Clone, Serialize)]
pub struct TailscaleStatus {
    /// Binary found and `--version` answered.
    pub installed: bool,
    pub version: Option<String>,
    /// Path actually used.
    pub path: String,
    /// Origin: "data" (`<data_dir>/bin`, managed by Auris) or "path" (PATH).
    pub source: &'static str,
    /// Path managed by Auris, where `install` writes the binaries.
    pub managed_path: String,
}

/// Response of `POST /api/remote-access/tailscale/install` (#874).
#[derive(Debug, Clone, Serialize)]
pub struct TailscaleInstallReport {
    pub installed: bool,
    pub version: Option<String>,
    pub path: String,
    /// Stable release downloaded (e.g. "1.106.7").
    pub release: String,
}

/// Response of the user-triggered `up` / `serve` actions (#874).
#[derive(Debug, Clone, Serialize)]
pub struct TailscaleCommandResult {
    /// The command exited successfully.
    pub ok: bool,
    /// Combined stdout/stderr, shown in the UI when the command fails or
    /// waits for authentication.
    pub output: String,
    /// Headless auth URL extracted from the output of `tailscale up`.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub login_url: Option<String>,
    /// Set when no Tailscale binary could be run at all.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub error: Option<String>,
}

#[cfg(test)]
mod tests;
