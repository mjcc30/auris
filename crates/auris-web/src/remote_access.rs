//! Remote access over Tailscale (#850 read-only status, #874 managed
//! install and user-triggered `up`/`serve` actions): the routes run the
//! `tailscale` binary and hand the output to `auris_core::remote_access`.
//! Also home of the Funnel guard. The download/install logic lives in
//! `auris_sources::tailscale`; this module is transport only.

use std::future::Future;
use std::path::Path;
use std::process::Stdio;
use std::time::Duration;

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
    RemoteAccess, RemoteSecurity, TailscaleCommandResult, TailscaleStatus, analyze,
    free_https_port, login_url_from_output,
};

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
            post(post_tailscale_serve),
        )
}

/// Candidate binaries, the Auris-managed one first (#874): a Tailscale
/// installed from this panel is not on the PATH, so it must be probed
/// before the system locations.
fn candidates(data_dir: &Path) -> Vec<String> {
    let mut v = vec![
        auris_sources::tailscale::managed_path(data_dir)
            .display()
            .to_string(),
    ];
    v.extend(CANDIDATES.iter().map(|s| s.to_string()));
    v
}

/// Outcome of one read-only `tailscale` invocation.
enum Run {
    /// The binary could not be started.
    NotFound,
    /// Started but printed nothing on stdout (stopped daemon, timeout…).
    Silent,
    Out(String),
}

async fn run_tailscale(bin: String, args: &'static [&'static str]) -> Run {
    let mut cmd = Command::new(&bin);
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
async fn probe_with<F, Fut>(run: F, candidates: &[String]) -> (Option<String>, Option<String>)
where
    F: Fn(String, &'static [&'static str]) -> Fut,
    Fut: Future<Output = Run>,
{
    for bin in candidates {
        match run(bin.clone(), &["status", "--json"]).await {
            Run::NotFound => continue,
            Run::Silent => return (Some(String::new()), None),
            Run::Out(status) => {
                let running = serde_json::from_str::<serde_json::Value>(&status)
                    .is_ok_and(|v| v["BackendState"] == "Running");
                let serve = if running {
                    match run(bin.clone(), &["serve", "status", "--json"]).await {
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
async fn read_first(candidates: &[String], args: &'static [&'static str]) -> Option<String> {
    for bin in candidates {
        match run_tailscale(bin.clone(), args).await {
            Run::NotFound => continue,
            Run::Silent => return None,
            Run::Out(o) => return Some(o),
        }
    }
    None
}

async fn get_remote_access(State(s): State<AppState>) -> Json<RemoteAccess> {
    let cands = candidates(&s.data_dir);
    let (status, serve) = probe_with(run_tailscale, &cands).await;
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

/// Arguments of the `serve` action for the given HTTPS and Auris ports.
fn serve_args(https_port: u16, auris_port: u16) -> Vec<String> {
    vec![
        "serve".into(),
        "--bg".into(),
        format!("--https={https_port}"),
        format!("http://127.0.0.1:{auris_port}"),
    ]
}

/// Connects the machine to the tailnet (#874). On a headless server
/// `tailscale up` prints a login URL: it is extracted from the output and
/// shown in the UI so the user can authenticate from any device.
async fn post_tailscale_up(State(s): State<AppState>) -> Json<TailscaleCommandResult> {
    let cands = candidates(&s.data_dir);
    Json(action_with(run_action, &cands, vec!["up".into()], UP_TIMEOUT).await)
}

/// Publishes Auris in HTTPS through Tailscale Serve (#874), on the first
/// free HTTPS port (same choice as the read-only status).
async fn post_tailscale_serve(State(s): State<AppState>) -> Json<TailscaleCommandResult> {
    let cands = candidates(&s.data_dir);
    let auris_port = s.bound_addr.read().unwrap().map_or(3000, |a| a.port());
    let serve_status = read_first(&cands, &["serve", "status", "--json"]).await;
    let https_port = free_https_port(serve_status.as_deref());
    Json(
        action_with(
            run_action,
            &cands,
            serve_args(https_port, auris_port),
            SERVE_TIMEOUT,
        )
        .await,
    )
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

    fn cands(v: &[&str]) -> Vec<String> {
        v.iter().map(|s| s.to_string()).collect()
    }

    #[test]
    fn managed_binary_is_the_first_candidate() {
        let dir = std::env::temp_dir().join("auris-ra-candidates-874");
        let c = candidates(&dir);
        assert_eq!(
            c[0],
            auris_sources::tailscale::managed_path(&dir)
                .display()
                .to_string()
        );
        assert_eq!(&c[1..], CANDIDATES);
    }

    #[tokio::test]
    async fn no_binary_anywhere_means_none() {
        let (status, serve) = probe_with(|_, _| async { Run::NotFound }, &cands(&["a"])).await;
        assert_eq!((status, serve), (None, None));
    }

    #[tokio::test]
    async fn falls_back_to_the_next_candidate() {
        let (status, serve) = probe_with(
            |bin, args| async move {
                if bin != CANDIDATES[1] {
                    return Run::NotFound;
                }
                Run::Out(if args[0] == "status" { RUNNING } else { "{}" }.into())
            },
            &cands(&[CANDIDATES[0], CANDIDATES[1]]),
        )
        .await;
        assert_eq!(status.as_deref(), Some(RUNNING));
        assert_eq!(serve.as_deref(), Some("{}"));
    }

    #[tokio::test]
    async fn silent_binary_is_installed_but_down() {
        let (status, serve) = probe_with(|_, _| async { Run::Silent }, &cands(&["a"])).await;
        assert_eq!((status.as_deref(), serve), (Some(""), None));
    }

    #[tokio::test]
    async fn serve_is_not_asked_when_not_connected() {
        let (status, serve) = probe_with(
            |_, args| async move {
                assert_eq!(args, ["status", "--json"], "read-only, status only");
                Run::Out(r#"{"BackendState":"Stopped"}"#.into())
            },
            &cands(&["a"]),
        )
        .await;
        assert!(status.is_some());
        assert_eq!(serve, None);
    }

    #[tokio::test]
    async fn only_read_commands_are_ever_run() {
        let seen = std::sync::Mutex::new(Vec::new());
        let seen_ref = &seen;
        probe_with(
            |_, args| async move {
                seen_ref.lock().unwrap().push(args.join(" "));
                Run::Out(RUNNING.into())
            },
            &cands(&["a"]),
        )
        .await;
        assert_eq!(
            *seen.lock().unwrap(),
            ["status --json", "serve status --json"]
        );
    }

    #[test]
    fn serve_args_match_the_documented_command() {
        assert_eq!(
            serve_args(8443, 3000),
            ["serve", "--bg", "--https=8443", "http://127.0.0.1:3000"]
        );
    }

    #[tokio::test]
    async fn action_falls_through_missing_binaries_and_extracts_the_login_url() {
        let r = action_with(
            |bin, _args, _timeout| async move {
                if bin == "missing" {
                    None
                } else {
                    Some(ActionRun {
                        output:
                            "To authenticate, visit:\n\n\thttps://login.tailscale.com/a/abc123\n"
                                .into(),
                        success: false,
                    })
                }
            },
            &cands(&["missing", "tailscale"]),
            vec!["up".into()],
            UP_TIMEOUT,
        )
        .await;
        assert!(!r.ok);
        assert_eq!(
            r.login_url.as_deref(),
            Some("https://login.tailscale.com/a/abc123")
        );
        assert!(r.error.is_none());
    }

    #[tokio::test]
    async fn action_without_any_binary_reports_an_error() {
        let r = action_with(
            |_, _, _| async { None },
            &cands(&["missing"]),
            vec!["up".into()],
            UP_TIMEOUT,
        )
        .await;
        assert!(!r.ok);
        assert!(r.login_url.is_none());
        assert!(r.error.is_some());
    }

    #[tokio::test]
    async fn action_keeps_the_output_printed_before_the_timeout() {
        // A command that prints the login URL then blocks: the URL must
        // survive the timeout kill (headless `tailscale up` flow, #874).
        #[cfg(windows)]
        let (bin, args): (String, Vec<String>) = (
            "cmd".into(),
            vec![
                "/c".into(),
                "echo https://login.tailscale.com/a/abc123&& ping -n 6 127.0.0.1 >nul".into(),
            ],
        );
        #[cfg(unix)]
        let (bin, args): (String, Vec<String>) = (
            "sh".into(),
            vec![
                "-c".into(),
                "echo https://login.tailscale.com/a/abc123; sleep 5".into(),
            ],
        );
        let r = run_action(bin, args, Duration::from_secs(2)).await.unwrap();
        assert!(!r.success, "killed on timeout");
        assert!(
            r.output.contains("https://login.tailscale.com/a/abc123"),
            "{}",
            r.output
        );
    }

    #[tokio::test]
    async fn action_reports_success_and_combined_output() {
        #[cfg(windows)]
        let (bin, args): (String, Vec<String>) = (
            "cmd".into(),
            vec!["/c".into(), "echo hello&& echo err 1>&2".into()],
        );
        #[cfg(unix)]
        let (bin, args): (String, Vec<String>) = (
            "sh".into(),
            vec!["-c".into(), "echo hello; echo err 1>&2".into()],
        );
        let r = run_action(bin, args, Duration::from_secs(10))
            .await
            .unwrap();
        assert!(r.success);
        assert!(r.output.contains("hello"), "{}", r.output);
        assert!(r.output.contains("err"), "{}", r.output);
    }

    #[tokio::test]
    async fn action_is_none_when_the_binary_does_not_exist() {
        let r = run_action(
            "definitely-not-a-binary-xyz-874".into(),
            vec![],
            Duration::from_secs(1),
        )
        .await;
        assert!(r.is_none());
    }
}
