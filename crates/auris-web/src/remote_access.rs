//! Remote access over Tailscale (#850 read-only status, #874 managed
//! install and user-triggered `up`/`serve` actions, #886 supervised rootless
//! `tailscaled`): the routes run the `tailscale` binary and hand the output
//! to `auris_core::remote_access`. Also home of the Funnel guard. The
//! download/install logic and the daemon supervisor live in
//! `auris_sources::tailscale`; this module is transport only. `redirect`
//! keeps port 80 of the Tailscale name leading to the HTTPS address (#940).

use std::future::Future;
use std::path::Path;
use std::process::Stdio;
use std::time::Duration;

use auris_core::RwLockExt;
use axum::{
    Json, Router,
    extract::{Request, State},
    http::{HeaderName, StatusCode},
    middleware::Next,
    response::{IntoResponse, Response},
    routing::{get, post},
};
use tokio::io::AsyncReadExt;
use tokio::process::Command;

use auris_core::remote_access::{
    NO_FREE_HTTPS_PORT, RemoteAccess, RemoteSecurity, TailscaleCommandResult, TailscaleStatus,
    analyze, auris_serve_flags, free_https_ports, login_url_from_output, published_https_port,
};

use crate::{AppState, auth};

mod redirect;
use redirect::answers_locally;
pub(crate) use redirect::{https_redirect, spawn_redirect_sync};

/// A slow or hung `tailscale` must not hang the settings page.
const RUN_TIMEOUT: Duration = Duration::from_secs(3);

/// `tailscale up` waits for the authentication to complete: long enough to
/// print the headless login URL, bounded so the request always answers.
const UP_TIMEOUT: Duration = Duration::from_secs(20);

/// `tailscale serve --bg` answers as soon as the config is applied.
const SERVE_TIMEOUT: Duration = Duration::from_secs(10);

/// Header Tailscale adds to every request that reaches us through Funnel.
const FUNNEL_HEADER: HeaderName = HeaderName::from_static("tailscale-funnel-request");

pub(crate) fn router() -> Router<AppState> {
    Router::new()
        .route("/api/remote-access", get(get_remote_access))
        .route(
            "/api/remote-access/tailscale/status",
            get(get_tailscale_status),
        )
        .route(
            "/api/remote-access/tailscale/install",
            post(post_tailscale_install),
        )
        .route("/api/remote-access/tailscale/up", post(post_tailscale_up))
        .route(
            "/api/remote-access/tailscale/serve",
            post(post_tailscale_serve).delete(delete_tailscale_serve),
        )
}

/// Candidate CLI binaries, the Auris-managed one first (#874, #886): a
/// Tailscale installed from this panel is not on the PATH, so it must be
/// probed before the system locations.
fn candidates(data_dir: &Path) -> Vec<String> {
    auris_sources::tailscale::cli_candidates(data_dir)
}

/// Outcome of one read-only `tailscale` invocation.
enum Run {
    /// The binary could not be started.
    NotFound,
    /// Started but printed nothing on stdout (stopped daemon, timeout…).
    Silent,
    Out(String),
}

async fn run_tailscale(bin: String, args: Vec<String>) -> Run {
    let mut cmd = Command::new(&bin);
    cmd.args(&args)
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

/// Prepends the managed `--socket=<path>` to a CLI invocation (#886): probe,
/// `up` and `serve` must all talk to the daemon Auris supervises. It is a
/// global flag of the CLI, so it goes before the subcommand (#893).
fn with_socket(args: Vec<String>, socket: &[String]) -> Vec<String> {
    socket.iter().cloned().chain(args).collect()
}

/// `(status, serve)` raw outputs for `analyze`: `status` is `None` only when no
/// binary exists, `serve` is only asked when the node is connected. Every
/// call carries the managed `--socket` when the supervisor settled on the
/// Auris-managed daemon (#886).
async fn probe_with<F, Fut>(
    run: F,
    candidates: &[String],
    socket: &[String],
) -> (Option<String>, Option<String>)
where
    F: Fn(String, Vec<String>) -> Fut,
    Fut: Future<Output = Run>,
{
    for bin in candidates {
        match run(
            bin.clone(),
            with_socket(vec!["status".into(), "--json".into()], socket),
        )
        .await
        {
            Run::NotFound => continue,
            Run::Silent => return (Some(String::new()), None),
            Run::Out(status) => {
                let running = serde_json::from_str::<serde_json::Value>(&status)
                    .is_ok_and(|v| v["BackendState"] == "Running");
                let serve = if running {
                    match run(
                        bin.clone(),
                        with_socket(
                            vec!["serve".into(), "status".into(), "--json".into()],
                            socket,
                        ),
                    )
                    .await
                    {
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

/// Output of a read-only command on the first candidate that starts.
async fn read_first(candidates: &[String], args: Vec<String>) -> Option<String> {
    for bin in candidates {
        match run_tailscale(bin.clone(), args.clone()).await {
            Run::NotFound => continue,
            Run::Silent => return None,
            Run::Out(o) => return Some(o),
        }
    }
    None
}

fn auris_port(s: &AppState) -> u16 {
    s.bound_addr.read_or_recover().map_or(3000, |a| a.port())
}

/// Reads the state of Tailscale, with the raw `serve` configuration. The
/// published address is remembered for the port 80 redirect (#940).
async fn read_state(s: &AppState) -> (RemoteAccess, Option<String>) {
    let cands = candidates(&s.data_dir);
    let sock = s.tailscale.socket_args();
    let (status, serve) = probe_with(run_tailscale, &cands, &sock).await;
    let security = RemoteSecurity {
        token_configured: auth::configured_token(s).is_some(),
        behind_tls_proxy: s.settings.read_or_recover().system.behind_tls_proxy,
    };
    let port = auris_port(s);
    let https_port = choose_https_port(serve.as_deref(), port, answers_locally).await;
    let access = analyze(
        status.as_deref(),
        serve.as_deref(),
        port,
        security,
        https_port,
    );
    // No answer is not "nothing published": keep the last address then.
    if serve.is_some() {
        s.tailscale.set_published_url(access.url.clone());
    }
    (access, serve)
}

async fn get_remote_access(State(s): State<AppState>) -> Json<RemoteAccess> {
    Json(read_state(&s).await.0)
}

/// Status of the Tailscale binary Auris can use (#874).
async fn get_tailscale_status(State(s): State<AppState>) -> Json<TailscaleStatus> {
    let dd = s.data_dir.clone();
    let res = tokio::task::spawn_blocking(move || auris_sources::tailscale::status(&dd)).await;
    Json(res.unwrap_or_else(|_| auris_sources::tailscale::status(&s.data_dir)))
}

/// Downloads and installs the official static Tailscale binaries into the
/// Auris-managed bin dir (#874). The UI asks for consent before calling.
async fn post_tailscale_install(State(s): State<AppState>) -> Json<serde_json::Value> {
    let dd = s.data_dir.clone();
    let res = tokio::task::spawn_blocking(move || auris_sources::tailscale::install(&dd)).await;
    match res {
        Ok(Ok(i)) => Json(serde_json::to_value(i).unwrap_or_default()),
        Ok(Err(e)) => Json(serde_json::json!({ "installed": false, "error": e.to_string() })),
        Err(e) => Json(serde_json::json!({ "installed": false, "error": e.to_string() })),
    }
}

/// Outcome of a user-triggered `tailscale` action (`up`/`serve`, #874).
struct ActionRun {
    /// Combined stdout + stderr, kept even when the command timed out.
    output: String,
    success: bool,
}

/// Runs a command on one binary with a bounded wait. `None` when the binary
/// cannot be started. On timeout the child is killed (kill_on_drop) but
/// whatever it already printed is kept — that is where the headless login
/// URL of `tailscale up` appears.
async fn run_action(bin: String, args: Vec<String>, timeout: Duration) -> Option<ActionRun> {
    let mut cmd = Command::new(&bin);
    cmd.args(&args)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .kill_on_drop(true);
    #[cfg(windows)]
    cmd.creation_flags(0x0800_0000); // CREATE_NO_WINDOW
    let mut child = cmd.spawn().ok()?;
    let mut stdout = child.stdout.take()?;
    let mut stderr = child.stderr.take()?;
    // Drain both pipes concurrently so a chatty command never blocks on a
    // full pipe buffer.
    let out_task = tokio::spawn(async move {
        let mut buf = Vec::new();
        let _ = stdout.read_to_end(&mut buf).await;
        buf
    });
    let err_task = tokio::spawn(async move {
        let mut buf = Vec::new();
        let _ = stderr.read_to_end(&mut buf).await;
        buf
    });
    let status = match tokio::time::timeout(timeout, child.wait()).await {
        Ok(Ok(st)) => Some(st),
        _ => {
            // Timed out or wait failed: dropping the child kills it, which
            // closes the pipes and lets the drain tasks finish.
            drop(child);
            None
        }
    };
    let out = out_task.await.unwrap_or_default();
    let err = err_task.await.unwrap_or_default();
    let mut output = String::from_utf8_lossy(&out).into_owned();
    output.push_str(&String::from_utf8_lossy(&err));
    Some(ActionRun {
        output: output.trim().to_string(),
        success: status.is_some_and(|s| s.success()),
    })
}

/// Runs `args` on the first candidate binary that starts.
async fn run_first<F, Fut>(
    run: F,
    candidates: &[String],
    args: Vec<String>,
    timeout: Duration,
) -> Option<ActionRun>
where
    F: Fn(String, Vec<String>, Duration) -> Fut,
    Fut: Future<Output = Option<ActionRun>>,
{
    for bin in candidates {
        if let Some(r) = run(bin.clone(), args.clone(), timeout).await {
            return Some(r);
        }
    }
    None
}

/// Runs a user-triggered action on the first candidate binary and shapes
/// the UI response (#874).
async fn action_with<F, Fut>(
    run: F,
    candidates: &[String],
    args: Vec<String>,
    timeout: Duration,
) -> TailscaleCommandResult
where
    F: Fn(String, Vec<String>, Duration) -> Fut,
    Fut: Future<Output = Option<ActionRun>>,
{
    match run_first(run, candidates, args, timeout).await {
        Some(r) => TailscaleCommandResult {
            ok: r.success,
            login_url: login_url_from_output(&r.output),
            output: r.output,
            error: None,
        },
        None => TailscaleCommandResult {
            ok: false,
            output: String::new(),
            login_url: None,
            error: Some(
                "no Tailscale binary found — install it from this panel or from https://tailscale.com/download"
                    .into(),
            ),
        },
    }
}

/// HTTPS port to publish Auris on: the one it already has, else the first one
/// free of a `tailscale serve` entry and of a program of this machine, which
/// the entry would hide over the tailnet (#963). A published Auris is not
/// checked: Tailscale's own listener may be what answers.
async fn choose_https_port<F, Fut>(serve: Option<&str>, auris_port: u16, answers: F) -> Option<u16>
where
    F: Fn(u16) -> Fut,
    Fut: Future<Output = bool>,
{
    if let Some(port) = published_https_port(serve, auris_port) {
        return Some(port);
    }
    for port in free_https_ports(serve) {
        if !answers(port).await {
            return Some(port);
        }
    }
    None
}

/// Runs the `serve` action on the chosen port, nothing when there is none.
async fn publish<F, Fut>(
    run: F,
    cands: &[String],
    sock: &[String],
    https_port: Option<u16>,
    auris_port: u16,
) -> TailscaleCommandResult
where
    F: Fn(String, Vec<String>, Duration) -> Fut,
    Fut: Future<Output = Option<ActionRun>>,
{
    let Some(https_port) = https_port else {
        return failure(NO_FREE_HTTPS_PORT.into());
    };
    let args = with_socket(serve_args(https_port, auris_port), sock);
    action_with(run, cands, args, SERVE_TIMEOUT).await
}

/// Arguments of the `serve` action for the given HTTPS and Auris ports.
fn serve_args(https_port: u16, auris_port: u16) -> Vec<String> {
    vec![
        "serve".into(),
        "--bg".into(),
        format!("--https={https_port}"),
        format!("http://127.0.0.1:{auris_port}"),
    ]
}

/// Starts the supervised rootless `tailscaled` when no daemon answers
/// (#886): on a headless server the configure flow needs it before `up`.
async fn ensure_daemon(s: &AppState) -> auris_core::Result<()> {
    let cli = candidates(&s.data_dir);
    let daemon = auris_sources::tailscale::daemon_candidates(&s.data_dir);
    s.tailscale.ensure_started(&cli, &daemon).await
}

/// Explicit error shaped for the UI when the daemon cannot start (#886).
fn daemon_error(e: &auris_core::AurisError) -> TailscaleCommandResult {
    failure(e.to_string())
}

/// Nothing was run, `error` says why.
fn failure(error: String) -> TailscaleCommandResult {
    TailscaleCommandResult {
        ok: false,
        output: String::new(),
        login_url: None,
        error: Some(error),
    }
}

/// Connects the machine to the tailnet (#874). On a headless server
/// `tailscale up` prints a login URL: it is extracted from the output and
/// shown in the UI so the user can authenticate from any device.
async fn post_tailscale_up(State(s): State<AppState>) -> Json<TailscaleCommandResult> {
    let cands = candidates(&s.data_dir);
    if let Err(e) = ensure_daemon(&s).await {
        return Json(daemon_error(&e));
    }
    let sock = s.tailscale.socket_args();
    Json(
        action_with(
            run_action,
            &cands,
            with_socket(vec!["up".into()], &sock),
            UP_TIMEOUT,
        )
        .await,
    )
}

/// Publishes Auris in HTTPS through Tailscale Serve (#874), on the port of
/// `choose_https_port` (same choice as the read-only status).
async fn post_tailscale_serve(State(s): State<AppState>) -> Json<TailscaleCommandResult> {
    let cands = candidates(&s.data_dir);
    if let Err(e) = ensure_daemon(&s).await {
        return Json(daemon_error(&e));
    }
    let sock = s.tailscale.socket_args();
    let port = auris_port(&s);
    let serve = read_serve(&cands, &sock).await;
    let https_port = choose_https_port(serve.as_deref(), port, answers_locally).await;
    let result = publish(run_action, &cands, &sock, https_port, port).await;
    if result.ok {
        redirect::sync(&s).await;
    }
    Json(result)
}

/// Raw `tailscale serve status --json`.
async fn read_serve(cands: &[String], sock: &[String]) -> Option<String> {
    let args = vec!["serve".into(), "status".into(), "--json".into()];
    read_first(cands, with_socket(args, sock)).await
}

/// Switches remote access off (#940): removes the HTTPS entry and the port 80
/// redirect, never an entry Auris did not create.
async fn delete_tailscale_serve(State(s): State<AppState>) -> Json<TailscaleCommandResult> {
    let cands = candidates(&s.data_dir);
    if let Err(e) = ensure_daemon(&s).await {
        return Json(daemon_error(&e));
    }
    let sock = s.tailscale.socket_args();
    let Some(serve) = read_serve(&cands, &sock).await else {
        return Json(daemon_error(&auris_core::AurisError::other(
            "the tailscale serve configuration could not be read",
        )));
    };
    let flags = auris_serve_flags(Some(&serve), auris_port(&s));
    let result = redirect::unpublish(run_action, &cands, &sock, flags).await;
    if result.ok {
        s.tailscale.set_published_url(None);
    }
    Json(result)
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
mod tests;
