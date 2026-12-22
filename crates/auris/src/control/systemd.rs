//! The `auris.service` unit installed by `install.sh` and the packages.

use std::path::PathBuf;
use std::process::Command;

use crate::config::default_data_dir;

const SERVICE: &str = "auris.service";

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Scope {
    System,
    User,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct Unit {
    pub(super) scope: Scope,
    /// Started, or about to be started again by systemd.
    pub(super) active: bool,
    /// systemd's own word: `active`, `inactive`, `failed`…
    pub(super) state: String,
    /// Port and data directory set by the unit itself.
    pub(super) port: Option<u16>,
    pub(super) data_dir: Option<PathBuf>,
}

/// Installed units, the system one first. Empty without systemd.
pub(super) fn units() -> Vec<Unit> {
    if !cfg!(target_os = "linux") {
        return Vec::new();
    }
    [Scope::System, Scope::User]
        .into_iter()
        .filter_map(|scope| parse(scope, &show(scope)?))
        .collect()
}

/// `None` without systemd, or without a session for the user units.
fn show(scope: Scope) -> Option<String> {
    let argv = show_argv(scope);
    let out = Command::new(&argv[0]).args(&argv[1..]).output().ok()?;
    out.status
        .success()
        .then(|| String::from_utf8_lossy(&out.stdout).into_owned())
}

fn argv(program: &str, scope: Scope, rest: &[&str]) -> Vec<String> {
    let user = (scope == Scope::User).then_some("--user");
    [program]
        .into_iter()
        .chain(user)
        .chain(rest.iter().copied())
        .map(str::to_string)
        .collect()
}

fn show_argv(scope: Scope) -> Vec<String> {
    let properties = "--property=LoadState,ActiveState,Environment,ExecStart";
    argv("systemctl", scope, &["show", SERVICE, properties])
}

/// Reads the `key=value` lines of `systemctl show`; `None` when the unit is
/// not installed.
fn parse(scope: Scope, text: &str) -> Option<Unit> {
    let value = |key: &str| {
        text.lines()
            .find_map(|l| l.strip_prefix(key)?.strip_prefix('='))
            .unwrap_or("")
    };
    if value("LoadState") != "loaded" {
        return None;
    }
    // ExecStart={ path=… ; argv[]=/usr/local/bin/auris serve --data-dir /var/lib/auris ; …
    let exec = value("ExecStart")
        .split_once("argv[]=")
        .and_then(|(_, rest)| rest.split(" ; ").next())
        .unwrap_or("");
    let option = |name: &str| {
        let mut words = exec.split_whitespace();
        words.find(|w| *w == name).and_then(|_| words.next())
    };
    let variable = |name: &str| {
        value("Environment")
            .split_whitespace()
            .find_map(|v| v.trim_matches('"').strip_prefix(name)?.strip_prefix('='))
    };
    let state = value("ActiveState").to_string();
    Some(Unit {
        scope,
        active: matches!(state.as_str(), "active" | "activating" | "reloading"),
        state,
        port: option("--port")
            .or(variable("AURIS_PORT"))
            .and_then(|p| p.parse().ok()),
        data_dir: option("--data-dir")
            .or(variable("AURIS_DATA_DIR"))
            .map(PathBuf::from),
    })
}

impl Unit {
    pub(super) fn label(&self) -> String {
        let scope = match self.scope {
            Scope::System => "system",
            Scope::User => "user",
        };
        format!("systemd {scope} unit {SERVICE}")
    }

    /// Directory of its config.toml.
    pub(super) fn dir(&self) -> PathBuf {
        self.data_dir.clone().unwrap_or_else(default_data_dir)
    }

    pub(super) fn systemctl(&self, verb: &str) -> Vec<String> {
        argv("systemctl", self.scope, &[verb, SERVICE])
    }

    pub(super) fn journalctl(&self, lines: usize, follow: bool) -> Vec<String> {
        // `--user -u` only reads the per-user journal, which a volatile journald
        // (Raspberry Pi OS) does not keep; `--user-unit` finds the lines in any
        let unit = match self.scope {
            Scope::System => "-u",
            Scope::User => "--user-unit",
        };
        let lines = lines.to_string();
        let mut argv = vec!["journalctl", unit, SERVICE, "-n", &lines, "--no-pager"];
        if follow {
            argv.push("-f");
        }
        argv.into_iter().map(str::to_string).collect()
    }

    /// Prints a line only when the journal has one that we may read.
    pub(super) fn journal_probe(&self) -> Vec<String> {
        let mut argv = self.journalctl(1, false);
        argv.push("-q".into()); // else "-- No entries --"
        argv
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// `systemctl show` of the unit written by install.sh.
    fn shown(state: &str) -> String {
        format!(
            "LoadState=loaded\nActiveState={state}\nEnvironment=AURIS_PORT=3010 RUST_LOG=info\n\
             ExecStart={{ path=/usr/local/bin/auris ; argv[]=/usr/local/bin/auris serve \
             --data-dir /var/lib/auris ; ignore_errors=no ; start_time=[n/a] ; pid=0 }}\n"
        )
    }

    #[test]
    fn parses_the_unit_of_install_sh_896() {
        let unit = parse(Scope::System, &shown("active")).unwrap();
        assert!(unit.active);
        assert_eq!(unit.port, Some(3010));
        assert_eq!(unit.data_dir, Some("/var/lib/auris".into()));
        assert_eq!(unit.label(), "systemd system unit auris.service");
        for (state, active) in [
            ("activating", true),
            ("reloading", true),
            ("inactive", false),
            ("failed", false),
            ("deactivating", false),
        ] {
            let unit = parse(Scope::User, &shown(state)).unwrap();
            assert_eq!((unit.active, unit.state.as_str()), (active, state));
        }
    }

    #[test]
    fn the_command_line_of_the_unit_wins_over_its_environment_896() {
        let text = shown("active").replace("auris serve", "auris serve --port 4000");
        assert_eq!(parse(Scope::System, &text).unwrap().port, Some(4000));
    }

    #[test]
    fn a_missing_or_masked_unit_is_not_installed_896() {
        for state in ["not-found", "masked", "error"] {
            let text = format!("LoadState={state}\nActiveState=inactive\n");
            assert_eq!(parse(Scope::System, &text), None, "{state}");
        }
        assert_eq!(parse(Scope::System, ""), None);
    }

    #[test]
    fn argv_for_both_scopes_896() {
        let line = |argv: Vec<String>| argv.join(" ");
        let system = parse(Scope::System, &shown("active")).unwrap();
        let user = parse(Scope::User, &shown("active")).unwrap();
        for verb in ["start", "stop", "restart"] {
            assert_eq!(
                line(system.systemctl(verb)),
                format!("systemctl {verb} auris.service")
            );
            assert_eq!(
                line(user.systemctl(verb)),
                format!("systemctl --user {verb} auris.service")
            );
        }
        assert_eq!(
            line(system.journalctl(20, false)),
            "journalctl -u auris.service -n 20 --no-pager"
        );
        // not `--user`: with a volatile journal there is no per-user one (#941)
        assert_eq!(
            line(user.journalctl(5, true)),
            "journalctl --user-unit auris.service -n 5 --no-pager -f"
        );
        assert_eq!(
            line(system.journal_probe()),
            "journalctl -u auris.service -n 1 --no-pager -q"
        );
        assert_eq!(
            line(user.journal_probe()),
            "journalctl --user-unit auris.service -n 1 --no-pager -q"
        );
        assert_eq!(
            line(show_argv(Scope::User)),
            "systemctl --user show auris.service \
             --property=LoadState,ActiveState,Environment,ExecStart"
        );
    }
}
