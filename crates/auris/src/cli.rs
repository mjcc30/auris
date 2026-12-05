//! Command-line interface (clap).

use std::path::PathBuf;

use clap::{Parser, Subcommand};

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

#[derive(clap::Args, Debug, Clone)]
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
