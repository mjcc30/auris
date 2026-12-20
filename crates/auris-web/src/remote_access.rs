//! Remote access over Tailscale (#850), read-only transport: `GET
//! /api/remote-access` runs `tailscale status --json` and `tailscale serve
//! status --json` (never a write command) and hands the output to
//! `auris_core::remote_access::analyze`. Also home of the Funnel guard.

use std::future::Future;
use std::process::Stdio;
use std::time::Duration;

use axum::{
    Json, Router,
    extract::{Request, State},
    http::{HeaderName, StatusCode},
    middleware::Next,
    response::{IntoResponse, Response},
    routing::get,
};
use tokio::process::Command;

use auris_core::remote_access::{RemoteAccess, RemoteSecurity, analyze};

use crate::{AppState, auth};

/// `tailscale` on the PATH first, then the default install locations
/// (Windows and macOS do not always put the CLI on the PATH of a service).
const CANDIDATES: [&str; 3] = [
    "tailscale",
    r"C:\Program Files\Tailscale\tailscale.exe",
    "/Applications/Tailscale.app/Contents/MacOS/Tailscale",
];

/// A slow or hung `tailscale` must not hang the settings page.
const RUN_TIMEOUT: Duration = Duration::from_secs(3);

/// Header Tailscale adds to every request that reaches us through Funnel.
const FUNNEL_HEADER: HeaderName = HeaderName::from_static("tailscale-funnel-request");

pub(crate) fn router() -> Router<AppState> {
    Router::new().route("/api/remote-access", get(get_remote_access))
}

/// Outcome of one `tailscale` invocation.
enum Run {
    /// The binary could not be started.
    NotFound,
    /// Started but printed nothing on stdout (stopped daemon, timeout…).
    Silent,
    Out(String),
}

async fn run_tailscale(bin: &'static str, args: &'static [&'static str]) -> Run {
    let mut cmd = Command::new(bin);
    cmd.args(args)
        .stdin(Stdio::null())
        .stderr(Stdio::null())
        .kill_on_drop(true);
    #[cfg(windows)]
    cmd.creation_flags(0x0800_0000); // CREATE_NO_WINDOW
    let Ok(child) = cmd.stdout(Stdio::piped()).spawn() else {
        return Run::NotFound;
    };
    match tokio::time::timeout(RUN_TIMEOUT, child.wait_with_output()).await {
        Ok(Ok(out)) if !out.stdout.is_empty() => {
            Run::Out(String::from_utf8_lossy(&out.stdout).into_owned())
        }
        _ => Run::Silent,
    }
}

/// `(status, serve)` raw outputs for `analyze`: `status` is `None` only when no
/// binary exists, `serve` is only asked when the node is connected.
async fn probe_with<F, Fut>(run: F) -> (Option<String>, Option<String>)
where
    F: Fn(&'static str, &'static [&'static str]) -> Fut,
    Fut: Future<Output = Run>,
{
    for bin in CANDIDATES {
        match run(bin, &["status", "--json"]).await {
            Run::NotFound => continue,
            Run::Silent => return (Some(String::new()), None),
            Run::Out(status) => {
                let running = serde_json::from_str::<serde_json::Value>(&status)
                    .is_ok_and(|v| v["BackendState"] == "Running");
                let serve = if running {
                    match run(bin, &["serve", "status", "--json"]).await {
                        Run::Out(o) => Some(o),
                        _ => None,
                    }
                } else {
                    None
                };
                return (Some(status), serve);
            }
        }
    }
    (None, None)
}

async fn get_remote_access(State(s): State<AppState>) -> Json<RemoteAccess> {
    let (status, serve) = probe_with(run_tailscale).await;
    let auris_port = s.bound_addr.read().unwrap().map_or(3000, |a| a.port());
    let security = RemoteSecurity {
        token_configured: auth::configured_token(&s).is_some(),
        behind_tls_proxy: s.settings.read().unwrap().system.behind_tls_proxy,
    };
    Json(analyze(
        status.as_deref(),
        serve.as_deref(),
        auris_port,
        security,
    ))
}

/// Serve yes, Funnel no (#850): a request that Tailscale relays from the
/// public Internet carries `Tailscale-Funnel-Request`; it gets a bare 404 on
/// every route, before authentication.
pub(crate) async fn funnel_guard(req: Request, next: Next) -> Response {
    if req.headers().contains_key(FUNNEL_HEADER) {
        return StatusCode::NOT_FOUND.into_response();
    }
    next.run(req).await
}

#[cfg(test)]
mod tests {
    use super::*;

    const RUNNING: &str = r#"{"BackendState":"Running"}"#;

    #[tokio::test]
    async fn no_binary_anywhere_means_none() {
        let (status, serve) = probe_with(|_, _| async { Run::NotFound }).await;
        assert_eq!((status, serve), (None, None));
    }

    #[tokio::test]
    async fn falls_back_to_the_next_candidate() {
        let (status, serve) = probe_with(|bin, args| async move {
            if bin != CANDIDATES[1] {
                return Run::NotFound;
            }
            Run::Out(if args[0] == "status" { RUNNING } else { "{}" }.into())
        })
        .await;
        assert_eq!(status.as_deref(), Some(RUNNING));
        assert_eq!(serve.as_deref(), Some("{}"));
    }

    #[tokio::test]
    async fn silent_binary_is_installed_but_down() {
        let (status, serve) = probe_with(|_, _| async { Run::Silent }).await;
        assert_eq!((status.as_deref(), serve), (Some(""), None));
    }

    #[tokio::test]
    async fn serve_is_not_asked_when_not_connected() {
        let (status, serve) = probe_with(|_, args| async move {
            assert_eq!(args, ["status", "--json"], "read-only, status only");
            Run::Out(r#"{"BackendState":"Stopped"}"#.into())
        })
        .await;
        assert!(status.is_some());
        assert_eq!(serve, None);
    }

    #[tokio::test]
    async fn only_read_commands_are_ever_run() {
        let seen = std::sync::Mutex::new(Vec::new());
        let seen_ref = &seen;
        probe_with(|_, args| async move {
            seen_ref.lock().unwrap().push(args.join(" "));
            Run::Out(RUNNING.into())
        })
        .await;
        assert_eq!(
            *seen.lock().unwrap(),
            ["status --json", "serve status --json"]
        );
    }
}
