//! `http://<name>.ts.net` leads to `https://<name>.ts.net` (#940).
//!
//! `tailscale serve` proxies port 80 of the Tailscale name to a reserved path
//! of Auris, which answers with a redirect and nothing else: the interface is
//! never served over HTTP. The entry follows the HTTPS one: added after a
//! publication and at start, removed with it.

use std::future::Future;
use std::net::{IpAddr, SocketAddr};
use std::time::Duration;

use axum::{
    extract::{ConnectInfo, Request, State},
    http::{HeaderMap, StatusCode, header},
    middleware::Next,
    response::{IntoResponse, Redirect, Response},
};

use auris_core::remote_access::{
    HttpPort, REDIRECT_PATH, RemoteState, TailscaleCommandResult, http_port, redirect_location,
    redirect_target,
};

use super::{ActionRun, SERVE_TIMEOUT, action_with, auris_port, candidates, read_state};
use super::{run_action, with_socket};
use crate::AppState;

/// First wait of the start-up sync when Tailscale is not connected yet, then
/// doubled up to `LAST_RETRY`, then the same until it answers: a machine can
/// join the tailnet long after Auris started.
const FIRST_RETRY: Duration = Duration::from_secs(2);
const LAST_RETRY: Duration = Duration::from_secs(256);

/// Answers the requests of the port 80 entry; every other one goes on.
pub(crate) async fn https_redirect(
    State(s): State<AppState>,
    req: Request,
    next: Next,
) -> Response {
    if !req.uri().path().starts_with(REDIRECT_PATH) {
        return next.run(req).await;
    }
    let peer = req
        .extensions()
        .get::<ConnectInfo<SocketAddr>>()
        .map(|c| c.0.ip());
    let path = req.uri().path_and_query().map_or("", |p| p.as_str());
    let to = s
        .tailscale
        .published_url()
        .and_then(|url| location(&url, peer, req.headers(), path));
    match to {
        // Temporary: a browser must not remember it once remote access is off.
        Some(to) => Redirect::temporary(&to).into_response(),
        // Never the interface, e.g. while the published address is unknown.
        None => StatusCode::NOT_FOUND.into_response(),
    }
}

/// `tailscale serve` connects from this machine, keeps the `Host` the browser
/// typed and says `X-Forwarded-Proto: https` on its HTTPS port only
/// (`addProxyForwardedHeaders` in tailscale's `ipn/ipnlocal/serve.go`).
fn location(
    published: &str,
    peer: Option<IpAddr>,
    headers: &HeaderMap,
    path_and_query: &str,
) -> Option<String> {
    let text = |name: &str| headers.get(name).and_then(|v| v.to_str().ok());
    let local = peer.is_some_and(|ip| ip.to_canonical().is_loopback());
    let https = text("x-forwarded-proto").is_some_and(|p| p.eq_ignore_ascii_case("https"));
    if !local || https {
        return None;
    }
    redirect_location(published, text(header::HOST.as_str())?, path_and_query)
}

/// Installations that already have remote access on get the redirect at start.
pub(crate) fn spawn_redirect_sync(s: AppState) {
    tokio::spawn(async move { retry(|| sync(&s), FIRST_RETRY, LAST_RETRY).await });
}

/// Runs `attempt` until it returns true; the wait doubles up to `last`.
async fn retry<F, Fut>(attempt: F, first: Duration, last: Duration)
where
    F: Fn() -> Fut,
    Fut: Future<Output = bool>,
{
    let mut wait = first;
    while !attempt().await {
        tokio::time::sleep(wait).await;
        wait = (wait * 2).min(last);
    }
}

/// Brings the port 80 entry in line with the HTTPS publication. False when
/// Tailscale gave no answer yet.
pub(super) async fn sync(s: &AppState) -> bool {
    let (access, serve) = read_state(s).await;
    let Some(serve) = serve else {
        return nothing_to_wait_for(access.state);
    };
    let port = auris_port(s);
    let step = next_step(
        access.state == RemoteState::Ready,
        http_port(Some(&serve), port),
        answers_locally(80).await,
    );
    apply(
        run_action,
        &candidates(&s.data_dir),
        &s.tailscale.socket_args(),
        step,
        port,
    )
    .await;
    true
}

/// A stopped Tailscale may be connected later, a missing one is installed from
/// the settings, which publish and add the redirect themselves.
fn nothing_to_wait_for(state: RemoteState) -> bool {
    state == RemoteState::NotInstalled
}

/// The system itself accepts a loopback connection, at once even when the
/// program is busy. Only Windows reaches this limit: it takes 2 s to refuse.
const LOCAL_CHECK_TIMEOUT: Duration = Duration::from_millis(200);

/// A program of this machine listens on `port` (a NAS interface, a web
/// server): a `serve` entry would hide it over the tailnet (#940, #963).
pub(super) async fn answers_locally(port: u16) -> bool {
    let connect = tokio::net::TcpStream::connect(("127.0.0.1", port));
    matches!(
        tokio::time::timeout(LOCAL_CHECK_TIMEOUT, connect).await,
        Ok(Ok(_))
    )
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Step {
    Nothing,
    Add,
    /// The HTTPS entry is gone, the redirect leads nowhere.
    Remove,
    /// Port 80 belongs to someone else: say it, change nothing.
    LeaveAlone(&'static str),
}

fn next_step(published: bool, port80: HttpPort, host_uses_80: bool) -> Step {
    match (published, port80) {
        (true, HttpPort::Free) if host_uses_80 => Step::LeaveAlone("another program"),
        (true, HttpPort::Free) => Step::Add,
        (true, HttpPort::Taken) => Step::LeaveAlone("another tailscale serve entry"),
        (false, HttpPort::Auris) => Step::Remove,
        _ => Step::Nothing,
    }
}

async fn apply<F, Fut>(run: F, cands: &[String], sock: &[String], step: Step, auris_port: u16)
where
    F: Fn(String, Vec<String>, Duration) -> Fut,
    Fut: Future<Output = Option<ActionRun>>,
{
    let args = match step {
        Step::Nothing => return,
        Step::LeaveAlone(owner) => {
            tracing::info!(
                "tailscale: port 80 is used by {owner}, left alone: the Tailscale name needs https://"
            );
            return;
        }
        Step::Add => vec![
            "serve".into(),
            "--bg".into(),
            "--http=80".into(),
            redirect_target(auris_port),
        ],
        Step::Remove => off_args("--http=80".into()),
    };
    let command = args.join(" ");
    let r = action_with(run, cands, with_socket(args, sock), SERVE_TIMEOUT).await;
    if r.ok {
        tracing::info!("tailscale {command}: done");
    } else {
        // e.g. a CLI older than 1.52 has no --http: HTTPS keeps working.
        let why = r.error.unwrap_or(r.output);
        tracing::warn!("tailscale {command} failed, no redirect from port 80: {why}");
    }
}

/// `--set-path=/` limits `off` to the mount point of Auris: without it the CLI
/// removes every handler of the port.
fn off_args(port_flag: String) -> Vec<String> {
    vec![
        "serve".into(),
        port_flag,
        "--set-path=/".into(),
        "off".into(),
    ]
}

/// Removes the entries given by `auris_serve_flags`, all of them even when one
/// fails. Nothing to remove is a success.
pub(super) async fn unpublish<F, Fut>(
    run: F,
    cands: &[String],
    sock: &[String],
    port_flags: Vec<String>,
) -> TailscaleCommandResult
where
    F: Fn(String, Vec<String>, Duration) -> Fut,
    Fut: Future<Output = Option<ActionRun>>,
{
    let mut all = TailscaleCommandResult {
        ok: true,
        output: String::new(),
        login_url: None,
        error: None,
    };
    for flag in port_flags {
        let args = with_socket(off_args(flag), sock);
        let r = action_with(&run, cands, args, SERVE_TIMEOUT).await;
        all.ok &= r.ok;
        all.output = format!("{}\n{}", all.output, r.output).trim().to_string();
        all.error = all.error.or(r.error);
    }
    all
}

#[cfg(test)]
mod tests;
