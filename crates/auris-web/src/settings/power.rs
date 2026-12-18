//! Host power control endpoints (`POST /api/system/reboot` and `/shutdown`).

use axum::{Json, extract::State, http::StatusCode};

use crate::{AppState, PowerAction};

type PowerResult = Result<Json<serde_json::Value>, (StatusCode, Json<serde_json::Value>)>;

pub(super) async fn post_reboot(State(s): State<AppState>) -> PowerResult {
    power(s, PowerAction::Reboot).await
}

pub(super) async fn post_shutdown(State(s): State<AppState>) -> PowerResult {
    power(s, PowerAction::Shutdown).await
}

async fn power(s: AppState, action: PowerAction) -> PowerResult {
    if !s.power_control {
        return Err((
            StatusCode::FORBIDDEN,
            Json(serde_json::json!({
                "error": "redémarrer/éteindre est désactivé : passer `power_control = true` dans config.toml"
            })),
        ));
    }
    let res = if let Some(ops) = s.power_ops.clone() {
        ops(action)
    } else {
        tokio::task::spawn_blocking(move || real_power(action))
            .await
            .unwrap_or_else(|e| Err(format!("échec de la tâche système : {e}")))
    };
    if let Err(msg) = res {
        let status = power_error_status(&msg);
        tracing::warn!(?action, %status, error = %msg, "power command failed");
        return Err((status, Json(serde_json::json!({ "error": msg }))));
    }
    let name = match action {
        PowerAction::Reboot => "reboot",
        PowerAction::Shutdown => "shutdown",
    };
    Ok(Json(serde_json::json!({ "ok": true, "action": name })))
}

#[derive(Debug, Clone, PartialEq, Eq)]
enum CmdOutcome {
    Ok,
    NotFound(String),
    Failed(String),
}

/// Returns true when a power command error indicates missing OS privileges.
fn is_permission_error(msg: &str) -> bool {
    let s = msg.to_lowercase();
    [
        "access denied",
        "access is denied",
        "permission denied",
        "interactive authentication required",
        "password is required",
        "no tty present",
        "operation not permitted",
        "must be root",
        "not super-user",
        "not allowed",
        "accès refusé",
        "lecture du mot de passe",
    ]
    .iter()
    .any(|needle| s.contains(needle))
}

fn power_error_status(msg: &str) -> StatusCode {
    if is_permission_error(msg) {
        StatusCode::FORBIDDEN
    } else {
        StatusCode::INTERNAL_SERVER_ERROR
    }
}

#[cfg(any(unix, test))]
fn with_power_hint(msg: &str) -> String {
    format!(
        "{msg} — configurer /etc/sudoers.d/auris-power (« auris ALL=(root) NOPASSWD: /usr/bin/systemctl reboot, /usr/bin/systemctl poweroff ») ou une règle polkit (voir docs/PACKAGING.md)"
    )
}

fn exec_power_command(prog: &str, args: &[&str]) -> CmdOutcome {
    match std::process::Command::new(prog).args(args).output() {
        Ok(out) if out.status.success() => CmdOutcome::Ok,
        Ok(out) => {
            let stderr = String::from_utf8_lossy(&out.stderr).trim().to_string();
            let stdout = String::from_utf8_lossy(&out.stdout).trim().to_string();
            let detail = if !stderr.is_empty() {
                stderr
            } else if !stdout.is_empty() {
                stdout
            } else {
                format!(
                    "{prog}: code de sortie {}",
                    out.status
                        .code()
                        .map(|c| c.to_string())
                        .unwrap_or_else(|| "signal".into())
                )
            };
            CmdOutcome::Failed(detail)
        }
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
            CmdOutcome::NotFound(format!("{prog}: {e}"))
        }
        Err(e) => CmdOutcome::Failed(format!("{prog}: {e}")),
    }
}

#[cfg(any(unix, test))]
fn run_power_unix<F>(action: PowerAction, mut run: F) -> Result<(), String>
where
    F: FnMut(&str, &[&str]) -> CmdOutcome,
{
    let (sc_arg, fallback, sbin_fallback, fb_args): (&str, &str, &str, &[&str]) = match action {
        PowerAction::Reboot => ("reboot", "reboot", "/sbin/reboot", &[]),
        PowerAction::Shutdown => ("poweroff", "shutdown", "/sbin/shutdown", &["-h", "now"]),
    };
    match run("systemctl", &[sc_arg]) {
        CmdOutcome::Ok => return Ok(()),
        CmdOutcome::Failed(msg) => {
            if is_permission_error(&msg) {
                return match run("sudo", &["-n", "systemctl", sc_arg]) {
                    CmdOutcome::Ok => Ok(()),
                    CmdOutcome::Failed(sudo_msg) => Err(with_power_hint(&sudo_msg)),
                    CmdOutcome::NotFound(_) => Err(with_power_hint(&msg)),
                };
            }
            return Err(msg);
        }
        CmdOutcome::NotFound(_) => {}
    }
    let (chosen, outcome) = match run(fallback, fb_args) {
        CmdOutcome::NotFound(_) => (sbin_fallback, run(sbin_fallback, fb_args)),
        other => (fallback, other),
    };
    match outcome {
        CmdOutcome::Ok => Ok(()),
        CmdOutcome::NotFound(msg) => Err(msg),
        CmdOutcome::Failed(msg) => {
            if is_permission_error(&msg) {
                let mut sudo_args = Vec::with_capacity(2 + fb_args.len());
                sudo_args.push("-n");
                sudo_args.push(chosen);
                sudo_args.extend_from_slice(fb_args);
                match run("sudo", &sudo_args) {
                    CmdOutcome::Ok => Ok(()),
                    CmdOutcome::Failed(sudo_msg) => Err(with_power_hint(&sudo_msg)),
                    CmdOutcome::NotFound(_) => Err(with_power_hint(&msg)),
                }
            } else {
                Err(msg)
            }
        }
    }
}

#[cfg(any(windows, test))]
fn run_power_windows<F>(action: PowerAction, mut run: F) -> Result<(), String>
where
    F: FnMut(&str, &[&str]) -> CmdOutcome,
{
    let args: &[&str] = match action {
        PowerAction::Reboot => &["/r", "/t", "0"],
        PowerAction::Shutdown => &["/s", "/t", "0"],
    };
    match run("shutdown", args) {
        CmdOutcome::Ok => Ok(()),
        CmdOutcome::NotFound(msg) | CmdOutcome::Failed(msg) => Err(msg),
    }
}

/// Runs the real OS power command and reports spawn or non-zero exit failures.
fn real_power(action: PowerAction) -> Result<(), String> {
    #[cfg(unix)]
    {
        run_power_unix(action, exec_power_command)
    }
    #[cfg(windows)]
    {
        run_power_windows(action, exec_power_command)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn power_error_status_classifies_permission_vs_server_771() {
        assert_eq!(
            power_error_status("Call to Reboot failed: Access denied"),
            StatusCode::FORBIDDEN
        );
        assert_eq!(
            power_error_status("Access is denied.(5)"),
            StatusCode::FORBIDDEN
        );
        assert_eq!(
            power_error_status("sudo: a password is required"),
            StatusCode::FORBIDDEN
        );
        assert_eq!(
            power_error_status("Interactive authentication required."),
            StatusCode::FORBIDDEN
        );
        assert_eq!(
            power_error_status("System has not been booted with systemd"),
            StatusCode::INTERNAL_SERVER_ERROR
        );
        assert_eq!(
            power_error_status("reboot: No such file or directory"),
            StatusCode::INTERNAL_SERVER_ERROR
        );
    }

    #[test]
    fn run_power_unix_uses_systemctl_then_sudo_on_permission_denied_771() {
        let mut calls = Vec::new();
        let res = run_power_unix(PowerAction::Reboot, |prog, args| {
            calls.push((
                prog.to_string(),
                args.iter().map(|s| s.to_string()).collect::<Vec<_>>(),
            ));
            if prog == "systemctl" {
                CmdOutcome::Failed("Call to Reboot failed: Access denied".into())
            } else {
                CmdOutcome::Ok
            }
        });
        assert!(res.is_ok());
        assert_eq!(
            calls,
            vec![
                ("systemctl".into(), vec!["reboot".into()]),
                (
                    "sudo".into(),
                    vec!["-n".into(), "systemctl".into(), "reboot".into()]
                ),
            ]
        );
    }

    #[test]
    fn run_power_unix_returns_actionable_hint_when_sudo_blocked_771() {
        let err = run_power_unix(PowerAction::Shutdown, |prog, args| {
            if prog == "systemctl" {
                assert_eq!(args, &["poweroff"]);
                CmdOutcome::Failed("Call to PowerOff failed: Access denied".into())
            } else {
                assert_eq!(prog, "sudo");
                assert_eq!(args, &["-n", "systemctl", "poweroff"]);
                CmdOutcome::Failed("sudo: a password is required".into())
            }
        })
        .unwrap_err();
        assert!(err.contains("sudo: a password is required"), "{err}");
        assert!(err.contains("/etc/sudoers.d/auris-power"), "{err}");
        assert_eq!(power_error_status(&err), StatusCode::FORBIDDEN);
    }

    #[test]
    fn run_power_unix_returns_hint_when_sudo_missing_771() {
        let err = run_power_unix(PowerAction::Reboot, |prog, _| {
            if prog == "systemctl" {
                CmdOutcome::Failed("Interactive authentication required.".into())
            } else {
                CmdOutcome::NotFound("sudo: not found".into())
            }
        })
        .unwrap_err();
        assert!(
            err.contains("Interactive authentication required."),
            "{err}"
        );
        assert!(err.contains("/etc/sudoers.d/auris-power"), "{err}");
    }

    #[test]
    fn run_power_unix_propagates_non_permission_systemctl_error_without_sudo_771() {
        let mut calls = 0;
        let err = run_power_unix(PowerAction::Reboot, |prog, _| {
            calls += 1;
            assert_eq!(prog, "systemctl");
            CmdOutcome::Failed("System has not been booted with systemd".into())
        })
        .unwrap_err();
        assert_eq!(calls, 1);
        assert!(err.contains("systemd"), "{err}");
        assert_eq!(power_error_status(&err), StatusCode::INTERNAL_SERVER_ERROR);
    }

    #[test]
    fn run_power_unix_falls_back_to_sbin_when_systemctl_and_path_missing_771() {
        let mut calls = Vec::new();
        let res = run_power_unix(PowerAction::Shutdown, |prog, args| {
            calls.push((
                prog.to_string(),
                args.iter().map(|s| s.to_string()).collect::<Vec<_>>(),
            ));
            match prog {
                "systemctl" | "shutdown" => CmdOutcome::NotFound(format!("{prog}: not found")),
                "/sbin/shutdown" => CmdOutcome::Failed("shutdown: must be root".into()),
                "sudo" => CmdOutcome::Ok,
                other => panic!("unexpected prog {other}"),
            }
        });
        assert!(res.is_ok());
        assert_eq!(
            calls,
            vec![
                ("systemctl".into(), vec!["poweroff".into()]),
                ("shutdown".into(), vec!["-h".into(), "now".into()]),
                ("/sbin/shutdown".into(), vec!["-h".into(), "now".into()]),
                (
                    "sudo".into(),
                    vec![
                        "-n".into(),
                        "/sbin/shutdown".into(),
                        "-h".into(),
                        "now".into()
                    ]
                ),
            ]
        );
    }

    #[test]
    fn run_power_unix_reports_missing_fallback_and_non_permission_error_771() {
        let err = run_power_unix(PowerAction::Reboot, |prog, _| {
            CmdOutcome::NotFound(format!("{prog}: not found"))
        })
        .unwrap_err();
        assert!(err.contains("/sbin/reboot"), "{err}");

        let err2 = run_power_unix(PowerAction::Reboot, |prog, _| match prog {
            "systemctl" => CmdOutcome::NotFound("systemctl: not found".into()),
            "reboot" => CmdOutcome::Failed("reboot: bus error".into()),
            other => panic!("unexpected {other}"),
        })
        .unwrap_err();
        assert_eq!(err2, "reboot: bus error");

        let err3 = run_power_unix(PowerAction::Reboot, |prog, _| match prog {
            "systemctl" => CmdOutcome::NotFound("systemctl: not found".into()),
            "reboot" => CmdOutcome::Failed("reboot: Operation not permitted".into()),
            "sudo" => CmdOutcome::NotFound("sudo: not found".into()),
            other => panic!("unexpected {other}"),
        })
        .unwrap_err();
        assert!(err3.contains("Operation not permitted"), "{err3}");
        assert!(err3.contains("/etc/sudoers.d/auris-power"), "{err3}");

        let err4 = run_power_unix(PowerAction::Reboot, |prog, _| match prog {
            "systemctl" => CmdOutcome::NotFound("systemctl: not found".into()),
            "reboot" => CmdOutcome::Failed("reboot: Operation not permitted".into()),
            "sudo" => CmdOutcome::Failed("sudo: a password is required".into()),
            other => panic!("unexpected {other}"),
        })
        .unwrap_err();
        assert!(err4.contains("sudo: a password is required"), "{err4}");
        assert!(err4.contains("/etc/sudoers.d/auris-power"), "{err4}");
    }

    #[test]
    fn run_power_unix_succeeds_directly_on_systemctl_and_fallback_771() {
        assert!(run_power_unix(PowerAction::Reboot, |_, _| CmdOutcome::Ok).is_ok());
        assert!(
            run_power_unix(PowerAction::Reboot, |prog, _| match prog {
                "systemctl" => CmdOutcome::NotFound("no".into()),
                "reboot" => CmdOutcome::Ok,
                other => panic!("unexpected {other}"),
            })
            .is_ok()
        );
    }

    #[test]
    fn run_power_windows_passes_expected_flags_and_errors_771() {
        let mut seen = Vec::new();
        assert!(
            run_power_windows(PowerAction::Reboot, |p, a| {
                seen.push((
                    p.to_string(),
                    a.iter().map(|s| s.to_string()).collect::<Vec<_>>(),
                ));
                CmdOutcome::Ok
            })
            .is_ok()
        );
        assert!(
            run_power_windows(PowerAction::Shutdown, |p, a| {
                seen.push((
                    p.to_string(),
                    a.iter().map(|s| s.to_string()).collect::<Vec<_>>(),
                ));
                CmdOutcome::Failed("Access is denied.(5)".into())
            })
            .is_err()
        );
        assert!(
            run_power_windows(PowerAction::Reboot, |_, _| {
                CmdOutcome::NotFound("missing".into())
            })
            .is_err()
        );
        assert_eq!(
            seen,
            vec![
                (
                    "shutdown".into(),
                    vec!["/r".into(), "/t".into(), "0".into()]
                ),
                (
                    "shutdown".into(),
                    vec!["/s".into(), "/t".into(), "0".into()]
                ),
            ]
        );
    }

    #[test]
    fn exec_power_command_reports_not_found_ok_and_nonzero_exit_771() {
        assert!(matches!(
            exec_power_command("auris-nonexistent-power-binary-771", &[]),
            CmdOutcome::NotFound(_)
        ));
        #[cfg(windows)]
        {
            assert_eq!(
                exec_power_command("cmd", &["/C", "exit", "0"]),
                CmdOutcome::Ok
            );
            assert_eq!(
                exec_power_command("cmd", &["/C", "echo boom 1>&2 & exit 1"]),
                CmdOutcome::Failed("boom".into())
            );
            assert_eq!(
                exec_power_command("cmd", &["/C", "echo out-err & exit 1"]),
                CmdOutcome::Failed("out-err".into())
            );
            let empty = exec_power_command("cmd", &["/C", "exit", "7"]);
            assert!(
                matches!(empty, CmdOutcome::Failed(ref s) if s.contains("7")),
                "{empty:?}"
            );
        }
        #[cfg(unix)]
        {
            assert_eq!(exec_power_command("sh", &["-c", "exit 0"]), CmdOutcome::Ok);
            assert_eq!(
                exec_power_command("sh", &["-c", "echo boom >&2; exit 1"]),
                CmdOutcome::Failed("boom".into())
            );
            assert_eq!(
                exec_power_command("sh", &["-c", "echo out-err; exit 1"]),
                CmdOutcome::Failed("out-err".into())
            );
            let empty = exec_power_command("sh", &["-c", "exit 7"]);
            assert!(
                matches!(empty, CmdOutcome::Failed(ref s) if s.contains("7")),
                "{empty:?}"
            );
        }
    }
}
