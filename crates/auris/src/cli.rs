//! Command-line interface (clap).

use std::path::PathBuf;

use clap::{Parser, Subcommand};

use crate::config::AppConfig;

#[derive(Parser)]
#[command(name = "auris", version, about = "Lecteur audiophile cross-plateforme (style Volumio) en Rust", long_about = None)]
pub struct Cli {
    #[command(subcommand)]
    pub command: Option<Command>,
}

#[derive(Subcommand)]
pub enum Command {
    /// Start the server (web UI + player). Default command.
    Serve(ServeArgs),
    #[command(flatten)]
    Control(ControlCommand),
    /// Check and apply an update from GitHub.
    Update,
    /// List detected audio output devices (DACs).
    AudioDevices,
    /// On Windows, writes the DAC's WASAPI "Default Format" as 24-bit PCM
    /// at the DoP carrier so .dsf files play in native DoP. Run while idle
    /// (no playback), then replug the DAC or restart
    /// the Windows audio service for the engine to adopt the format.
    AudioDopSetup {
        /// DoP carrier in Hz (default 176400 = DSD64).
        #[arg(long, default_value_t = 176_400)]
        rate: u32,
        /// DAC name (see `auris audio-devices`) [default: default output].
        #[arg(long)]
        device: Option<String>,
    },
    /// List detected removable disks (USB sticks, external drives).
    UsbDevices,
    /// Install a Desktop shortcut + a Windows startup launch.
    Shortcut,
    /// Print the version.
    Version,
}

/// Commands that act on the running server (#896).
#[derive(Subcommand, Debug)]
pub enum ControlCommand {
    /// Show whether the server runs (exit code 0) or is stopped (3).
    Status(InstanceArgs),
    /// Start the installed service, or a detached server when there is none.
    Start {
        #[command(flatten)]
        instance: InstanceArgs,
        /// Open the page of the server in the browser, also when it already runs.
        #[arg(long)]
        open: bool,
    },
    /// Stop the server cleanly.
    Stop(InstanceArgs),
    /// Stop the server, then start it again.
    Restart(InstanceArgs),
    /// Re-read config.toml without interrupting playback.
    Reload(InstanceArgs),
    /// Print the last lines of the server log.
    Logs {
        #[command(flatten)]
        instance: InstanceArgs,
        /// Keep printing new lines as they are written.
        #[arg(short, long)]
        follow: bool,
        /// Number of lines to print.
        #[arg(short = 'n', long, default_value_t = 50)]
        lines: usize,
    },
}

/// Which server a [`ControlCommand`] acts on.
#[derive(clap::Args, Debug, Clone, Default)]
pub struct InstanceArgs {
    /// Port of the server [default: the one it runs on, else config.toml, else 3000]
    #[arg(long, env = "AURIS_PORT")]
    pub port: Option<u16>,
    /// Data directory of the server
    #[arg(long, env = "AURIS_DATA_DIR")]
    pub data_dir: Option<PathBuf>,
    /// Access token of the server [default: the one in config.toml]
    #[arg(long, env = "AURIS_TOKEN", hide_env_values = true)]
    pub token: Option<String>,
}

#[derive(clap::Args, Debug, Clone, Default)]
pub struct ServeArgs {
    /// Port of the web UI [env: AURIS_PORT=] [default: 3000]
    #[arg(long, env = "AURIS_PORT")]
    pub port: Option<u16>,
    /// Listen address [env: AURIS_HOST=] [default: 0.0.0.0]
    #[arg(long, env = "AURIS_HOST")]
    pub host: Option<String>,
    /// Data directory (library, config) [env: AURIS_DATA_DIR=]
    #[arg(long, env = "AURIS_DATA_DIR")]
    pub data_dir: Option<PathBuf>,
    /// DAC name to use (see `auris audio-devices`) [env: AURIS_DEVICE=]
    #[arg(long, env = "AURIS_DEVICE")]
    pub device: Option<String>,
    /// Initial volume 0-100 [env: AURIS_VOLUME=] [default: 80]
    #[arg(long, env = "AURIS_VOLUME")]
    pub volume: Option<u8>,
    /// Disable the automatic update [env: AURIS_AUTO_UPDATE=]
    #[arg(long, env = "AURIS_AUTO_UPDATE")]
    pub no_auto_update: bool,
    /// Do not open the browser automatically at startup [env: AURIS_NO_OPEN=]
    #[arg(long, env = "AURIS_NO_OPEN")]
    pub no_open: bool,
}

impl ServeArgs {
    /// Applies the command-line overrides, stronger than env and file.
    pub(crate) fn apply_to(&self, config: &mut AppConfig) {
        if let Some(p) = self.port {
            config.port = p;
        }
        if let Some(h) = &self.host {
            config.host = h.clone();
        }
        if let Some(d) = &self.device {
            config.audio_device = Some(d.clone());
        }
        if let Some(v) = self.volume {
            config.volume = v.min(100);
        }
        if self.no_auto_update {
            config.auto_update = false;
        }
    }

    /// Command line that starts this server again: `running` is what these
    /// arguments and the environment gave. What comes from config.toml is left
    /// out, so that a restart reads it again.
    pub(crate) fn restart_argv(&self, running: &AppConfig) -> Vec<String> {
        // a bare `auris` has no arguments, but reads the same variables
        let set = |name: &str| std::env::var_os(name).is_some();
        let dir = crate::config::start_dir(self.data_dir.clone());
        let dir = std::path::absolute(&dir).unwrap_or(dir);
        let mut argv = vec!["serve".into(), "--no-open".into()];
        let mut option = |name: &str, value: String| argv.extend([name.to_string(), value]);
        option("--data-dir", dir.to_string_lossy().into_owned());
        if self.port.is_some() || set("AURIS_PORT") {
            option("--port", running.port.to_string());
        }
        if self.host.is_some() || set("AURIS_HOST") {
            option("--host", running.host.clone());
        }
        if self.volume.is_some() || set("AURIS_VOLUME") {
            option("--volume", running.volume.to_string());
        }
        if let Some(d) = self.device.clone().or(std::env::var("AURIS_DEVICE").ok()) {
            option("--device", d);
        }
        if self.no_auto_update {
            argv.push("--no-auto-update".into());
        }
        argv
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn env() -> std::sync::RwLockReadGuard<'static, ()> {
        crate::config::TEST_ENV
            .read()
            .unwrap_or_else(|e| e.into_inner())
    }

    fn parse(line: &[&str]) -> Command {
        let argv = ["auris"].iter().chain(line);
        Cli::try_parse_from(argv).unwrap().command.unwrap()
    }

    #[test]
    fn control_commands_take_the_instance_options_896() {
        let _env = env();
        for name in ["status", "start", "stop", "restart", "reload"] {
            let line = [name, "--port", "8123", "--data-dir", "d", "--token", "t"];
            let args = match parse(&line) {
                Command::Control(
                    ControlCommand::Status(a)
                    | ControlCommand::Start { instance: a, .. }
                    | ControlCommand::Stop(a)
                    | ControlCommand::Restart(a)
                    | ControlCommand::Reload(a),
                ) => a,
                _ => panic!("{name} is not a control command"),
            };
            assert_eq!(args.port, Some(8123), "{name}");
            assert_eq!(args.data_dir, Some("d".into()), "{name}");
            assert_eq!(args.token.as_deref(), Some("t"), "{name}");
        }
    }

    /// The installer, the start at login and `auris-launcher` run these: an
    /// update from the web page replaces `auris.exe` only.
    #[test]
    fn commands_of_the_windows_launcher_1092() {
        let _env = env();
        let opens = |line: &[&str]| match parse(line) {
            Command::Control(ControlCommand::Start { open, .. }) => open,
            _ => panic!("not start"),
        };
        assert!(opens(&["start", "--open"]));
        assert!(!opens(&["start"]));
        assert!(matches!(
            parse(&["stop"]),
            Command::Control(ControlCommand::Stop(_))
        ));
    }

    #[test]
    fn logs_options_896() {
        let _env = env();
        let logs = |line: &[&str]| match parse(line) {
            Command::Control(ControlCommand::Logs { follow, lines, .. }) => (follow, lines),
            _ => panic!("not logs"),
        };
        assert_eq!(logs(&["logs"]), (false, 50));
        assert_eq!(logs(&["logs", "-f", "-n", "20"]), (true, 20));
        assert_eq!(logs(&["logs", "--follow", "--lines", "5"]), (true, 5));
        assert!(Cli::try_parse_from(["auris", "logs", "-n", "many"]).is_err());
    }

    #[test]
    fn restart_argv_starts_the_same_server_896() {
        let _env = env();
        let dir = std::env::temp_dir().join("auris data");
        let args = ServeArgs {
            port: Some(8123),
            host: Some("127.0.0.1".into()),
            data_dir: Some(dir.clone()),
            device: Some("My DAC".into()),
            volume: Some(30),
            no_auto_update: true,
            no_open: false,
        };
        let mut running = AppConfig::default();
        args.apply_to(&mut running);
        let argv = args.restart_argv(&running);
        let argv: Vec<&str> = argv.iter().map(String::as_str).collect();
        let Command::Serve(again) = parse(&argv) else {
            panic!("not serve: {argv:?}");
        };
        assert_eq!(again.port, Some(8123));
        assert_eq!(again.host.as_deref(), Some("127.0.0.1"));
        assert_eq!(again.data_dir, Some(dir));
        assert_eq!(again.device.as_deref(), Some("My DAC"));
        assert_eq!(again.volume, Some(30));
        assert!(again.no_auto_update && again.no_open);
    }

    #[test]
    fn restart_argv_leaves_config_toml_values_out_896() {
        let _env = env();
        let running = AppConfig {
            port: 4000,
            ..Default::default()
        };
        let argv = ServeArgs::default().restart_argv(&running);
        assert!(!argv.contains(&"4000".to_string()), "{argv:?}");
    }
}
