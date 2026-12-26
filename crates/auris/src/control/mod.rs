//! `auris status|start|stop|restart|reload|logs` (#896): the command line side.
//!
//! A server that runs as a systemd service is handed to `systemctl` (which
//! would restart a process stopped behind its back); any other one is reached
//! over HTTP on this machine. Exit codes: 0 done, 1 failed, 3 not running.

mod http;
mod instance;
mod logs;
mod process;
mod systemd;

use std::net::SocketAddr;
use std::path::PathBuf;
use std::time::{Duration, Instant};

use anyhow::{Context, Result, bail};
use auris_core::{ReloadReport, StopReply};
use clap::Parser as _;

use crate::cli::{Cli, Command, ControlCommand, InstanceArgs};
use instance::{Instance, Running};

pub(crate) use instance::{Listening, is_auris};

const NOT_RUNNING: i32 = 3;
/// A server opens its library before it answers: slow on a Pi's SD card.
const START_TIMEOUT: Duration = Duration::from_secs(60);
const STOP_TIMEOUT: Duration = Duration::from_secs(30);
/// Reload may wait for a CamillaDSP or a network share.
const RELOAD_TIMEOUT: Duration = Duration::from_secs(60);
const POLL: Duration = Duration::from_millis(200);

/// Runs a command and returns the exit code of the process.
pub(crate) fn run(command: ControlCommand) -> Result<i32> {
    match command {
        ControlCommand::Status(args) => Ok(status(&Instance::find(&args))),
        ControlCommand::Start { instance, open } => {
            let code = start(&Instance::find(&instance), &instance)?;
            if open && code == 0 {
                open_page(&instance)?;
            }
            Ok(code)
        }
        ControlCommand::Stop(args) => stop(&Instance::find(&args)),
        ControlCommand::Restart(args) => restart(&Instance::find(&args), &args),
        ControlCommand::Reload(args) => reload(&Instance::find(&args)),
        ControlCommand::Logs {
            instance,
            follow,
            lines,
        } => show_logs(&Instance::find(&instance), lines, follow),
    }
}

fn status(instance: &Instance) -> i32 {
    let service = match &instance.unit {
        Some(u) => format!("{} ({})", u.label(), u.state),
        None => "none".into(),
    };
    let running = instance.running();
    // not `Unit::active`: a service that keeps crashing is `activating`
    let active = instance.unit.as_ref().is_some_and(|u| u.state == "active");
    if running.is_none() && !active {
        println!("auris is stopped\n  service: {service}");
        return NOT_RUNNING;
    }
    println!("auris is running");
    match running {
        Some(Running {
            addr,
            info: Some(i),
        }) => {
            println!("  version: {} ({})", i.version, i.git);
            println!("  uptime:  {}", uptime(i.uptime_secs));
            println!("  address: http://{addr}/ (port {})", addr.port());
        }
        Some(Running { addr, info: None }) => {
            println!("  address: http://{addr}/ (port {})", addr.port());
            println!("  details: access token required (--token or AURIS_TOKEN)");
        }
        None => println!("  address: no answer yet"),
    }
    println!("  service: {service}");
    0
}

fn start(instance: &Instance, args: &InstanceArgs) -> Result<i32> {
    if let Some(r) = instance.running() {
        println!("auris is already running: http://{}/", r.addr);
        return Ok(0);
    }
    if let Some(unit) = &instance.unit {
        return process::run(&unit.systemctl("start"));
    }
    if let Some(port) = instance.port_in_use() {
        bail!(
            "port {port} is used by another program: close it, or set another `port` in config.toml"
        );
    }
    let mut argv = vec!["serve".to_string(), "--no-open".into()];
    if let Some(p) = args.port {
        argv.extend(["--port".into(), p.to_string()]);
    }
    if let Some(d) = &args.data_dir {
        argv.extend(["--data-dir".into(), d.to_string_lossy().into_owned()]);
    }
    launch(&argv, args)
}

/// Opens the page of the server once it answers: one just started by
/// systemctl may not yet.
fn open_page(args: &InstanceArgs) -> Result<()> {
    let deadline = Instant::now() + START_TIMEOUT;
    loop {
        if let Some(r) = Instance::find(args).running() {
            return process::open_page(&format!("http://{}/", r.addr));
        }
        if Instant::now() > deadline {
            bail!("the server does not answer yet: see `auris logs`");
        }
        std::thread::sleep(POLL);
    }
}

/// Starts a detached server and waits until it answers.
fn launch(argv: &[String], args: &InstanceArgs) -> Result<i32> {
    // the message box of `auris-launcher` shows it to someone without a terminal
    let log = || Instance::by_hand(args).log_file().display().to_string();
    let mut child = process::spawn_detached(argv)?;
    let deadline = Instant::now() + START_TIMEOUT;
    while Instant::now() < deadline {
        // looked up again: a new config.toml may have moved the port
        if let Some(r) = Instance::by_hand(args).running() {
            println!("auris started: http://{}/ (pid {})", r.addr, child.id());
            return Ok(0);
        }
        if let Some(status) = child.try_wait()? {
            bail!("the server stopped at startup ({status}): see {}", log());
        }
        std::thread::sleep(POLL);
    }
    bail!(
        "the server (pid {}) does not answer yet: see {}",
        child.id(),
        log()
    )
}

fn stop(instance: &Instance) -> Result<i32> {
    if let Some(unit) = instance.active_unit() {
        return process::run(&unit.systemctl("stop"));
    }
    match instance.running() {
        Some(r) => {
            stop_over_http(instance, r.addr)?;
            println!("auris stopped");
        }
        None => println!("{}", instance.not_running()),
    }
    Ok(0)
}

fn restart(instance: &Instance, args: &InstanceArgs) -> Result<i32> {
    if let Some(unit) = instance.active_unit() {
        return process::run(&unit.systemctl("restart"));
    }
    let Some(r) = instance.running() else {
        return start(instance, args);
    };
    instance
        .check_config(r.addr)
        .context("not restarted, the server still runs")?;
    let stopped = stop_over_http(instance, r.addr)?;
    println!("auris stopped");
    launch(&stopped.args, &same_server(&stopped.args, args))
}

/// Where the server started with `argv` will be found.
fn same_server(argv: &[String], args: &InstanceArgs) -> InstanceArgs {
    let argv = std::iter::once("auris").chain(argv.iter().map(String::as_str));
    match Cli::try_parse_from(argv).map(|cli| cli.command) {
        Ok(Some(Command::Serve(serve))) => InstanceArgs {
            port: serve.port,
            data_dir: serve.data_dir,
            token: args.token.clone(),
        },
        _ => args.clone(),
    }
}

/// Asks for an orderly stop and waits for the end of the process: its data
/// directory stays locked until then.
fn stop_over_http(instance: &Instance, addr: SocketAddr) -> Result<StopReply> {
    let body = instance.post(addr, "/api/server/stop", STOP_TIMEOUT)?;
    let reply: StopReply = serde_json::from_value(body).context("unexpected reply to stop")?;
    let deadline = Instant::now() + STOP_TIMEOUT;
    while process::is_alive(reply.pid) {
        if Instant::now() > deadline {
            bail!("the server (pid {}) is still stopping", reply.pid);
        }
        std::thread::sleep(POLL);
    }
    Ok(reply)
}

fn reload(instance: &Instance) -> Result<i32> {
    let Some(r) = instance.running() else {
        eprintln!("{}", instance.not_running());
        return Ok(NOT_RUNNING);
    };
    let body = instance
        .post(r.addr, "/api/server/reload", RELOAD_TIMEOUT)
        .context("config.toml was not reloaded, nothing changed")?;
    let report: ReloadReport =
        serde_json::from_value(body).context("unexpected reply to reload")?;
    print!("{}", describe(&report));
    Ok(0)
}

fn describe(report: &ReloadReport) -> String {
    let list = |title: &str, keys: &[String]| match keys {
        [] => String::new(),
        keys => format!("{title}:\n  {}\n", keys.join("\n  ")),
    };
    let text = list("applied", &report.applied)
        + &list(
            "restart required (`auris restart`)",
            &report.restart_required,
        );
    if text.is_empty() {
        return "config.toml has not changed\n".into();
    }
    text
}

fn show_logs(instance: &Instance, lines: usize, follow: bool) -> Result<i32> {
    let path = match instance.journal() {
        Some(unit) if process::prints(&unit.journal_probe()) => {
            return process::run(&unit.journalctl(lines, follow));
        }
        Some(unit) => {
            let path = file_instead(unit)?;
            eprintln!("no line in the journal, reading {}", path.display());
            path
        }
        None => instance.log_file(),
    };
    logs::print(&path, lines, follow, &mut std::io::stdout().lock())
        .with_context(|| format!("cannot read {}", path.display()))?;
    Ok(0)
}

/// The log file to print when the journal of `unit` gives no line: it may be
/// empty, or closed to this user.
fn file_instead(unit: &systemd::Unit) -> Result<PathBuf> {
    let path = logs::path_in(&unit.dir());
    let hint = match unit.scope {
        systemd::Scope::System => " (try `sudo auris logs`)",
        systemd::Scope::User => "",
    };
    let nothing = format!("no line in the journal of {}", unit.label());
    let size = std::fs::metadata(&path)
        .with_context(|| format!("{nothing}, and cannot read {}{hint}", path.display()))?
        .len();
    if size == 0 {
        bail!("{nothing}, and {} is empty{hint}", path.display());
    }
    Ok(path)
}

fn uptime(secs: i64) -> String {
    let (days, hours, minutes) = (secs / 86_400, secs / 3_600 % 24, secs / 60 % 60);
    match (days, hours, minutes) {
        (0, 0, 0) => format!("{secs}s"),
        (0, 0, m) => format!("{m}m {:02}s", secs % 60),
        (0, h, m) => format!("{h}h {m:02}m"),
        (d, h, m) => format!("{d}d {h:02}h {m:02}m"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_service_that_keeps_crashing_does_not_run_896() {
        let code = |state: &str| {
            // nobody listens there any more
            let free = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
            let port = Some(free.local_addr().unwrap().port());
            drop(free);
            let args = InstanceArgs {
                port,
                ..Default::default()
            };
            let unit = systemd::Unit {
                scope: systemd::Scope::User,
                active: true,
                state: state.into(),
                port,
                data_dir: Some(std::env::temp_dir().join("auris-no-such-dir-896")),
            };
            status(&Instance::resolve(&args, vec![unit]))
        };
        assert_eq!(code("active"), 0);
        assert_eq!(code("activating"), NOT_RUNNING);
    }

    #[test]
    fn a_silent_journal_gives_way_to_the_log_file_of_the_unit_941() {
        let dir = std::env::temp_dir().join(format!("auris-logs-941-{}", std::process::id()));
        let unit = systemd::Unit {
            scope: systemd::Scope::User,
            active: true,
            state: "active".into(),
            port: None,
            data_dir: Some(dir.clone()),
        };
        let log = dir.join("logs/auris.log");
        std::fs::create_dir_all(dir.join("logs")).unwrap();
        let why = || format!("{:#}", file_instead(&unit).unwrap_err());
        let missing = why();
        std::fs::write(&log, "").unwrap();
        let empty = why();
        std::fs::write(&log, "line\n").unwrap();
        let found = file_instead(&unit);
        std::fs::remove_dir_all(&dir).unwrap();
        assert_eq!(found.unwrap(), log);
        for message in [missing, empty] {
            assert!(message.contains(&unit.label()), "{message}");
            assert!(message.contains(&log.display().to_string()), "{message}");
        }
    }

    #[test]
    fn uptime_is_readable_896() {
        assert_eq!(uptime(0), "0s");
        assert_eq!(uptime(59), "59s");
        assert_eq!(uptime(61), "1m 01s");
        assert_eq!(uptime(3_725), "1h 02m");
        assert_eq!(uptime(90_061), "1d 01h 01m");
    }

    #[test]
    fn a_restarted_server_is_looked_for_where_it_was_started_896() {
        let args = InstanceArgs {
            port: Some(1),
            data_dir: None,
            token: Some("t".into()),
        };
        let argv = ["serve", "--no-open", "--data-dir", "d", "--port", "2"];
        let found = same_server(&argv.map(str::to_string), &args);
        assert_eq!((found.port, found.data_dir), (Some(2), Some("d".into())));
        assert_eq!(found.token.as_deref(), Some("t"));
        // a reply this version cannot read
        let found = same_server(&["--what".to_string()], &args);
        assert_eq!((found.port, found.data_dir), (Some(1), None));
    }

    #[test]
    fn the_reload_report_names_both_lists_896() {
        let report = |applied: &[&str], restart: &[&str]| {
            describe(&ReloadReport {
                applied: applied.iter().map(|s| s.to_string()).collect(),
                restart_required: restart.iter().map(|s| s.to_string()).collect(),
            })
        };
        assert_eq!(report(&[], &[]), "config.toml has not changed\n");
        assert_eq!(report(&["a", "b"], &[]), "applied:\n  a\n  b\n");
        let text = report(&["a"], &["port"]);
        assert!(text.starts_with("applied:\n  a\n"), "{text}");
        assert!(text.ends_with("(`auris restart`):\n  port\n"), "{text}");
    }
}
