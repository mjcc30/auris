//! Tests of the rootless `tailscaled` supervisor (#886). Every process is a
//! fake binary (`.bat` / `.sh` script): no real Tailscale, no network, no
//! real socket is ever touched.

use super::*;
use std::path::{Path, PathBuf};

fn temp_dir(tag: &str) -> PathBuf {
    std::env::temp_dir().join(format!("auris-tailscaled-{tag}-{}", uuid::Uuid::new_v4()))
}

fn s(p: &Path) -> String {
    p.display().to_string()
}

fn script_path(dir: &Path, name: &str) -> PathBuf {
    dir.join(if cfg!(windows) {
        format!("{name}.bat")
    } else {
        format!("{name}.sh")
    })
}

fn count_lines(path: &Path) -> usize {
    std::fs::read_to_string(path)
        .map(|c| c.lines().filter(|l| !l.is_empty()).count())
        .unwrap_or(0)
}

async fn wait_until<F: Fn() -> bool>(f: F, timeout: Duration) -> bool {
    let start = std::time::Instant::now();
    while start.elapsed() < timeout {
        if f() {
            return true;
        }
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    f()
}

/// Fake `tailscale` CLI. `behavior`: "none" never answers, "default" answers
/// JSON only WITHOUT `--socket` (a system daemon is up), "managed" answers
/// JSON only WITH `--socket=<path>` as the FIRST argument (a global flag
/// of the real CLI: after the subcommand it is rejected, #893).
fn write_fake_cli(path: &Path, behavior: &str) {
    #[cfg(windows)]
    let body = match behavior {
        "none" => "@echo off\r\nexit /b 1\r\n".to_string(),
        "default" => "@echo off\r\necho %* | findstr /C:\"--socket\" >nul\r\nif errorlevel 1 goto answer\r\nexit /b 1\r\n:answer\r\necho {\"BackendState\":\"Running\"}\r\n".to_string(),
        "managed" => "@echo off\r\nset a=%1\r\nif not \"%a:~0,9%\"==\"--socket=\" exit /b 1\r\necho {\"BackendState\":\"Running\"}\r\n".to_string(),
        other => panic!("unknown behavior {other}"),
    };
    #[cfg(unix)]
    let body = match behavior {
        "none" => "#!/bin/sh\nexit 1\n".to_string(),
        "default" => "#!/bin/sh\ncase \" $* \" in *\" --socket\"*) exit 1 ;; *) echo '{\"BackendState\":\"Running\"}' ;; esac\n".to_string(),
        "managed" => "#!/bin/sh\ncase \"$1\" in --socket=*) echo '{\"BackendState\":\"Running\"}' ;; *) exit 1 ;; esac\n".to_string(),
        other => panic!("unknown behavior {other}"),
    };
    std::fs::write(path, body).unwrap();
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o755)).unwrap();
    }
}

/// Fake `tailscaled`. Appends one line to `log` per spawn and optionally
/// records its argv (one arg per line) in `argv_log`, renamed into place once
/// complete so a reader never sees a partial file (#915). `behavior`: "crash"
/// exits at once, "alive" beats in `heartbeat` forever, "flaky" exits once
/// (marker file) then beats forever.
fn write_fake_daemon(
    path: &Path,
    log: &Path,
    heartbeat: &Path,
    marker: &Path,
    argv_log: Option<&Path>,
    behavior: &str,
) {
    #[cfg(windows)]
    let argv_block = argv_log.map_or(String::new(), |p| {
        format!(":argloop\r\nif \"%~1\"==\"\" goto argdone\r\necho %~1>>\"{0}.tmp\"\r\nshift\r\ngoto argloop\r\n:argdone\r\nmove /y \"{0}.tmp\" \"{0}\" >nul\r\n", p.display())
    });
    #[cfg(unix)]
    let argv_block = argv_log.map_or(String::new(), |p| {
        format!(
            "for a in \"$@\"; do echo \"$a\" >> \"{0}.tmp\"; done\nmv \"{0}.tmp\" \"{0}\"\n",
            p.display()
        )
    });
    #[cfg(windows)]
    let beat = format!(
        ":beat\r\necho beat>>\"{}\"\r\nping -n 1 127.0.0.1 >nul\r\ngoto beat\r\n",
        heartbeat.display()
    );
    #[cfg(unix)]
    let beat = format!(
        "while true; do echo beat >> \"{}\"; sleep 0.1; done\n",
        heartbeat.display()
    );
    #[cfg(windows)]
    let body = {
        let head = format!(
            "@echo off\r\necho spawn>>\"{}\"\r\n{argv_block}",
            log.display()
        );
        match behavior {
            "crash" => format!("{head}exit /b 1\r\n"),
            "alive" => format!("{head}{beat}"),
            "flaky" => format!(
                "{head}if exist \"{}\" goto beat\r\necho x>\"{}\"\r\nexit /b 1\r\n{beat}",
                marker.display(),
                marker.display()
            ),
            other => panic!("unknown behavior {other}"),
        }
    };
    #[cfg(unix)]
    let body = {
        let head = format!(
            "#!/bin/sh\necho spawn >> \"{}\"\n{argv_block}",
            log.display()
        );
        match behavior {
            "crash" => format!("{head}exit 1\n"),
            "alive" => format!("{head}{beat}"),
            "flaky" => format!(
                "{head}if [ ! -f \"{}\" ]; then\n  touch \"{}\"\n  exit 1\nfi\n{beat}",
                marker.display(),
                marker.display()
            ),
            other => panic!("unknown behavior {other}"),
        }
    };
    std::fs::write(path, body).unwrap();
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o755)).unwrap();
    }
}

#[test]
fn socket_and_statedir_live_under_the_data_dir_886() {
    let dir = Path::new("data");
    assert_eq!(statedir(dir), PathBuf::from("data").join("tailscale"));
    assert_eq!(
        socket_path(dir),
        PathBuf::from("data")
            .join("tailscale")
            .join("tailscaled.sock")
    );
}

#[test]
fn daemon_argv_is_fixed_and_rootless_886() {
    let dir = Path::new("data");
    assert_eq!(
        daemon_args(dir),
        vec![
            "--tun=userspace-networking".to_string(),
            format!("--statedir={}", statedir(dir).display()),
            format!("--socket={}", socket_path(dir).display()),
        ]
    );
}

#[test]
fn managed_state_exists_only_with_a_statedir_886() {
    let dir = temp_dir("state");
    assert!(!managed_state_exists(&dir));
    std::fs::create_dir_all(statedir(&dir)).unwrap();
    assert!(managed_state_exists(&dir));
    std::fs::remove_dir_all(&dir).ok();
}

#[tokio::test]
async fn existing_system_daemon_prevents_a_second_daemon_886() {
    let dir = temp_dir("system");
    std::fs::create_dir_all(&dir).unwrap();
    let cli = script_path(&dir, "cli");
    write_fake_cli(&cli, "default");
    let daemon = script_path(&dir, "daemon");
    let log = dir.join("spawns.log");
    write_fake_daemon(
        &daemon,
        &log,
        &dir.join("hb.log"),
        &dir.join("marker"),
        None,
        "alive",
    );
    let d = TailscaleDaemon::new(dir.clone());
    let (cli_args, daemon_args) = (vec![s(&cli)], vec![s(&daemon)]);
    d.ensure_started(&cli_args, &daemon_args).await.unwrap();
    assert_eq!(d.mode(), Mode::Default);
    assert!(
        d.socket_args().is_empty(),
        "system daemon: the CLI keeps the default socket"
    );
    assert!(!log.exists(), "no second daemon may be started");
    // Still true on a second call: the system daemon is re-probed.
    d.ensure_started(&cli_args, &daemon_args).await.unwrap();
    assert!(!log.exists());
    d.stop().await;
    std::fs::remove_dir_all(&dir).ok();
}

#[tokio::test]
async fn managed_spawn_uses_the_fixed_argv_and_propagates_the_socket_886() {
    let dir = temp_dir("managed");
    std::fs::create_dir_all(&dir).unwrap();
    let cli = script_path(&dir, "cli");
    write_fake_cli(&cli, "none");
    let daemon = script_path(&dir, "daemon");
    let log = dir.join("spawns.log");
    let hb = dir.join("hb.log");
    let argv_log = dir.join("argv.log");
    write_fake_daemon(
        &daemon,
        &log,
        &hb,
        &dir.join("marker"),
        Some(&argv_log),
        "alive",
    );
    let d = TailscaleDaemon::new(dir.clone());
    d.ensure_started(&[s(&cli)], &[s(&daemon)]).await.unwrap();
    assert_eq!(d.mode(), Mode::Managed);
    assert_eq!(
        d.socket_args(),
        vec![format!("--socket={}", socket_path(&dir).display())]
    );
    // The fake daemon recorded its argv: fixed, rootless, no user input.
    assert!(
        wait_until(|| argv_log.exists(), Duration::from_secs(10)).await,
        "the daemon was spawned"
    );
    let argv = std::fs::read_to_string(&argv_log)
        .unwrap()
        .replace("\r\n", "\n");
    let expected = format!(
        "--tun=userspace-networking\n--statedir={}\n--socket={}\n",
        statedir(&dir).display(),
        socket_path(&dir).display()
    );
    assert_eq!(argv, expected);
    d.stop().await;
    std::fs::remove_dir_all(&dir).ok();
}

#[tokio::test]
async fn an_already_running_managed_daemon_is_adopted_886() {
    // The CLI answers JSON only with `--socket`: a managed daemon (orphan of
    // a previous Auris run, e.g. after an update restart) already answers.
    let dir = temp_dir("adopt");
    std::fs::create_dir_all(&dir).unwrap();
    let cli = script_path(&dir, "cli");
    write_fake_cli(&cli, "managed");
    let daemon = script_path(&dir, "daemon");
    let log = dir.join("spawns.log");
    write_fake_daemon(
        &daemon,
        &log,
        &dir.join("hb.log"),
        &dir.join("marker"),
        None,
        "alive",
    );
    let d = TailscaleDaemon::new(dir.clone());
    d.ensure_started(&[s(&cli)], &[s(&daemon)]).await.unwrap();
    assert_eq!(d.mode(), Mode::Managed);
    assert_eq!(
        d.socket_args(),
        vec![format!("--socket={}", socket_path(&dir).display())]
    );
    assert!(!log.exists(), "adopted, not respawned");
    d.stop().await;
    assert_eq!(d.mode(), Mode::Unsettled);
    std::fs::remove_dir_all(&dir).ok();
}

#[tokio::test]
async fn ensure_started_is_idempotent_886() {
    let dir = temp_dir("idempotent");
    std::fs::create_dir_all(&dir).unwrap();
    let cli = script_path(&dir, "cli");
    write_fake_cli(&cli, "none");
    let daemon = script_path(&dir, "daemon");
    let log = dir.join("spawns.log");
    write_fake_daemon(
        &daemon,
        &log,
        &dir.join("hb.log"),
        &dir.join("marker"),
        None,
        "alive",
    );
    let d = TailscaleDaemon::new(dir.clone());
    let (cli_args, daemon_args) = (vec![s(&cli)], vec![s(&daemon)]);
    d.ensure_started(&cli_args, &daemon_args).await.unwrap();
    d.ensure_started(&cli_args, &daemon_args).await.unwrap();
    assert!(wait_until(|| count_lines(&log) >= 1, Duration::from_secs(10)).await);
    tokio::time::sleep(Duration::from_millis(300)).await;
    assert_eq!(count_lines(&log), 1, "a running daemon is not respawned");
    d.stop().await;
    std::fs::remove_dir_all(&dir).ok();
}

#[tokio::test]
async fn crash_triggers_a_restart_that_comes_back_886() {
    // Flaky daemon: the first spawn exits, the restart stays alive.
    let dir = temp_dir("flaky");
    std::fs::create_dir_all(&dir).unwrap();
    let cli = script_path(&dir, "cli");
    write_fake_cli(&cli, "none");
    let daemon = script_path(&dir, "daemon");
    let log = dir.join("spawns.log");
    let hb = dir.join("hb.log");
    write_fake_daemon(&daemon, &log, &hb, &dir.join("marker"), None, "flaky");
    let d = TailscaleDaemon::with_limits(dir.clone(), 5, Duration::from_millis(20));
    d.ensure_started(&[s(&cli)], &[s(&daemon)]).await.unwrap();
    assert!(
        wait_until(|| count_lines(&hb) > 0, Duration::from_secs(15)).await,
        "the restarted daemon beats"
    );
    assert_eq!(count_lines(&log), 2, "one restart after the crash");
    assert_eq!(d.mode(), Mode::Managed);
    assert!(!d.socket_args().is_empty());
    d.stop().await;
    let size = std::fs::metadata(&hb).unwrap().len();
    tokio::time::sleep(Duration::from_millis(400)).await;
    assert_eq!(
        std::fs::metadata(&hb).unwrap().len(),
        size,
        "the restarted daemon was stopped too"
    );
    std::fs::remove_dir_all(&dir).ok();
}

#[tokio::test]
async fn crash_restart_is_bounded_886() {
    // Crash daemon: every spawn exits at once. With max_restarts = 2 the
    // supervisor spawns 1 + 2 times, then gives up.
    let dir = temp_dir("bounded");
    std::fs::create_dir_all(&dir).unwrap();
    let cli = script_path(&dir, "cli");
    write_fake_cli(&cli, "none");
    let daemon = script_path(&dir, "daemon");
    let log = dir.join("spawns.log");
    write_fake_daemon(
        &daemon,
        &log,
        &dir.join("hb.log"),
        &dir.join("marker"),
        None,
        "crash",
    );
    let d = TailscaleDaemon::with_limits(dir.clone(), 2, Duration::from_millis(20));
    d.ensure_started(&[s(&cli)], &[s(&daemon)]).await.unwrap();
    assert!(
        wait_until(|| count_lines(&log) >= 3, Duration::from_secs(15)).await,
        "initial spawn + 2 restarts"
    );
    // Any further restart would come after a backoff >= 20 ms: wait well
    // beyond, the count must not move.
    tokio::time::sleep(Duration::from_millis(800)).await;
    assert_eq!(
        count_lines(&log),
        3,
        "bounded: initial spawn + max_restarts, then give up"
    );
    assert!(
        wait_until(
            || d.inner.lock().unwrap().monitor.is_none(),
            Duration::from_secs(5)
        )
        .await,
        "the monitor gave up"
    );
    d.stop().await;
    std::fs::remove_dir_all(&dir).ok();
}

#[tokio::test]
async fn stop_kills_the_supervised_daemon_886() {
    let dir = temp_dir("stop");
    std::fs::create_dir_all(&dir).unwrap();
    let cli = script_path(&dir, "cli");
    write_fake_cli(&cli, "none");
    let daemon = script_path(&dir, "daemon");
    let hb = dir.join("hb.log");
    write_fake_daemon(
        &daemon,
        &dir.join("spawns.log"),
        &hb,
        &dir.join("marker"),
        None,
        "alive",
    );
    let d = TailscaleDaemon::new(dir.clone());
    d.ensure_started(&[s(&cli)], &[s(&daemon)]).await.unwrap();
    assert!(
        wait_until(|| count_lines(&hb) >= 2, Duration::from_secs(15)).await,
        "the daemon beats before the stop"
    );
    d.stop().await;
    assert_eq!(d.mode(), Mode::Unsettled);
    assert!(d.socket_args().is_empty());
    let size = std::fs::metadata(&hb).unwrap().len();
    tokio::time::sleep(Duration::from_millis(500)).await;
    assert_eq!(
        std::fs::metadata(&hb).unwrap().len(),
        size,
        "the daemon process was killed"
    );
    std::fs::remove_dir_all(&dir).ok();
}

#[tokio::test]
async fn no_daemon_binary_returns_an_explicit_error_886() {
    let dir = temp_dir("nobinary");
    std::fs::create_dir_all(&dir).unwrap();
    let cli = script_path(&dir, "cli");
    write_fake_cli(&cli, "none");
    let d = TailscaleDaemon::new(dir.clone());
    let missing = dir.join("missing-tailscaled");
    let err = d
        .ensure_started(&[s(&cli)], &[s(&missing)])
        .await
        .unwrap_err();
    let msg = err.to_string();
    assert!(msg.contains("tailscaled"), "{msg}");
    assert_eq!(d.mode(), Mode::Unsettled);
    assert!(d.socket_args().is_empty());
    std::fs::remove_dir_all(&dir).ok();
}

#[test]
fn the_published_address_is_remembered_and_forgotten_940() {
    let d = TailscaleDaemon::new(temp_dir("published"));
    assert_eq!(d.published_url(), None);
    let url = Some("https://box.example-tailnet.ts.net".to_string());
    d.set_published_url(url.clone());
    assert_eq!(d.published_url(), url);
    d.set_published_url(None);
    assert_eq!(d.published_url(), None);
}
