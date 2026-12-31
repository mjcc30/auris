//! Auris — audiophile cross-platform player in a single Rust binary.
//! AGPL v3 license. See README.md and docs/.

mod app;
#[cfg(test)]
mod app_tests;
mod cli;
mod commands;
mod config;
mod control;
mod launch;
mod reload;
mod remote;
mod restore;

use std::io::Write;
use std::sync::{Arc, Mutex, PoisonError};

use anyhow::Context as _;
use clap::Parser;

use cli::{Cli, Command, ServeArgs};

/// Logging to stderr + file (when a data-dir is known).
struct DualMake {
    file: Option<Arc<Mutex<std::fs::File>>>,
}

struct DualWriter {
    file: Option<Arc<Mutex<std::fs::File>>>,
}

impl Write for DualWriter {
    fn write(&mut self, buf: &[u8]) -> std::io::Result<usize> {
        let _ = std::io::stderr().write_all(buf);
        if let Some(f) = &self.file {
            // not `lock_or_recover`: it logs, which would come back here and deadlock
            let _ = f
                .lock()
                .unwrap_or_else(PoisonError::into_inner)
                .write_all(buf);
        }
        Ok(buf.len())
    }

    fn flush(&mut self) -> std::io::Result<()> {
        if let Some(f) = &self.file {
            f.lock().unwrap_or_else(PoisonError::into_inner).flush()?;
        }
        std::io::stderr().flush()
    }
}

impl<'a> tracing_subscriber::fmt::MakeWriter<'a> for DualMake {
    type Writer = DualWriter;

    fn make_writer(&'a self) -> Self::Writer {
        DualWriter {
            file: self.file.clone(),
        }
    }
}

/// Initializes tracing: always stderr, + `<data-dir>/logs/auris.log` in `serve` mode.
fn init_logging(cli: &Cli) {
    let filter = tracing_subscriber::EnvFilter::try_from_default_env().unwrap_or_else(|_| {
        match &cli.command {
            // their output is for the terminal
            Some(Command::Control(_)) => "warn".into(),
            _ => "info,auris=debug".into(),
        }
    });
    let serve_args = match &cli.command {
        Some(Command::Serve(a)) => Some(a.clone()),
        None => Some(ServeArgs::default()),
        _ => None,
    };
    if let Some(args) = serve_args {
        let logs = config::start_dir(args.data_dir).join("logs");
        if std::fs::create_dir_all(&logs).is_ok() {
            let file = std::fs::OpenOptions::new()
                .create(true)
                .append(true)
                .open(logs.join("auris.log"));
            if let Ok(f) = file {
                tracing_subscriber::fmt()
                    .with_env_filter(filter)
                    .with_writer(DualMake {
                        file: Some(Arc::new(Mutex::new(f))),
                    })
                    .init();
                return;
            }
        }
    }
    tracing_subscriber::fmt().with_env_filter(filter).init();
}

/// What a stop leaves to the file work under way (a copy, a tag being read).
const LAST_FILES: std::time::Duration = std::time::Duration::from_secs(3);

fn main() -> anyhow::Result<()> {
    auris_core::abort_on_panic();
    let runtime = tokio::runtime::Runtime::new()?;
    let done = runtime.block_on(run());
    stop(runtime);
    done
}

/// Ends the tasks, and leaves a moment to the blocking threads: dropped, the
/// runtime would wait for one held by a share that hangs (#1011).
///
/// Such a thread may still wait on a timer of the runtime (the probe of a
/// source, a request to a host that is off). The timer then panics, which ends
/// a release build with an abort: that thread is put to sleep instead.
fn stop(runtime: tokio::runtime::Runtime) {
    let (me, as_before) = (std::thread::current().id(), std::panic::take_hook());
    std::panic::set_hook(Box::new(move |panic| {
        if std::thread::current().id() == me {
            return as_before(panic);
        }
        tracing::debug!("thread left by the stop: {panic}");
        loop {
            std::thread::park();
        }
    }));
    runtime.shutdown_timeout(LAST_FILES);
}

async fn run() -> anyhow::Result<()> {
    let cli = Cli::parse();
    init_logging(&cli);

    match cli.command {
        Some(Command::Serve(args)) => serve(args).await,
        Some(Command::Control(command)) => std::process::exit(control::run(command)?),
        // Outside an async context: run_update uses reqwest::blocking (internal
        // runtime) — spawn_blocking avoids the panic "Cannot drop a runtime in a
        // context where blocking is not allowed" (#206).
        Some(Command::Update) => tokio::task::spawn_blocking(|| commands::run_update(true))
            .await
            .context("tâche de mise à jour interrompue")?,
        Some(Command::AudioDevices) => {
            commands::list_audio_devices();
            Ok(())
        }
        Some(Command::AudioDopSetup { rate, device }) => commands::setup_dop_format(rate, device),
        Some(Command::UsbDevices) => {
            commands::list_usb_devices();
            Ok(())
        }
        Some(Command::Shortcut) => launch::install_shortcut(),
        Some(Command::Version) => {
            // Build stamp (#192): git commit + build date.
            let secs: i64 = env!("AURIS_BUILD_UNIX").parse().unwrap_or(0);
            let build = chrono::DateTime::from_timestamp(secs, 0)
                .map(|d| d.format("%Y-%m-%d %H:%M UTC").to_string())
                .unwrap_or_else(|| "inconnue".into());
            println!(
                "auris {} ({}, build {})",
                env!("CARGO_PKG_VERSION"),
                env!("AURIS_GIT_DESCRIBE"),
                build
            );
            Ok(())
        }
        None => serve(ServeArgs::default()).await,
    }
}

/// A detached server has no terminal: the log file must say why it stopped.
async fn serve(args: ServeArgs) -> anyhow::Result<()> {
    app::run_serve(args)
        .await
        .inspect_err(|e| tracing::error!("{e:#}"))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The probe of a source on a folder that hangs, and a request to a host
    /// that never answers, both still waiting when the server stops.
    #[test]
    fn a_stop_ends_no_thread_with_a_panic_1011() {
        use std::sync::mpsc::{RecvTimeoutError, channel};
        use std::time::Duration;

        // in a process of its own: the panic hook is the one of all the tests
        const CHILD: &str = "AURIS_TEST_STOP_1011";
        if std::env::var_os(CHILD).is_none() {
            let test = "tests::a_stop_ends_no_thread_with_a_panic_1011";
            let out = std::process::Command::new(std::env::current_exe().unwrap())
                .args(["--exact", test, "--nocapture"])
                .env(CHILD, "1")
                .output()
                .unwrap();
            let said = String::from_utf8_lossy(&out.stderr);
            assert!(out.status.success(), "{said}");
            return;
        }

        // as in `main`: `stop` has to come before it for the other threads
        auris_core::abort_on_panic();
        let dir = std::env::temp_dir().join(format!("auris-stop-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        // a pipe with no writer: its opening hangs like a share
        #[cfg(target_os = "linux")]
        assert!(
            std::process::Command::new("mkfifo")
                .arg(dir.join("a.wav"))
                .status()
                .unwrap()
                .success()
        );
        let source = auris_core::Source::new_local("nas", dir.to_str().unwrap());
        let id = source.id.clone();
        let sources = Arc::new(auris_sources::SourcesManager::new(vec![source]).unwrap());

        let runtime = tokio::runtime::Runtime::new().unwrap();
        let (probed, probe) = channel();
        let (timed, timer) = channel();
        let handle = runtime.handle().clone();
        runtime.spawn_blocking(move || {
            let health = handle.block_on(sources.probe(&id));
            probed.send(health.ok)
        });
        let handle = runtime.handle().clone();
        // what the HTTP client does until the host answers
        runtime.spawn_blocking(move || {
            let never = std::future::pending::<()>();
            let limit = Duration::from_secs(60);
            let answer = handle.block_on(async { tokio::time::timeout(limit, never).await });
            timed.send(answer.is_ok())
        });
        std::thread::sleep(Duration::from_millis(500));
        stop(runtime);

        // a thread that panicked has dropped its sender
        let asleep = Err(RecvTimeoutError::Timeout);
        assert_eq!(timer.recv_timeout(Duration::from_millis(100)), asleep);
        let probe = probe.recv_timeout(Duration::from_millis(100));
        if cfg!(target_os = "linux") {
            assert_eq!(probe, asleep);
        } else {
            assert_eq!(probe, Ok(true), "an empty folder answers");
        }
        let _ = std::fs::remove_dir_all(&dir);
        // at once: the end of the tests waits for the hook, held by the sleepers
        std::process::exit(0);
    }

    #[test]
    fn log_file_is_still_written_after_a_panic_in_a_lock_holder_615() {
        let path = std::env::temp_dir().join(format!("auris-log-615-{}.log", std::process::id()));
        let file = Arc::new(Mutex::new(std::fs::File::create(&path).unwrap()));
        let held = file.clone();
        let holder = std::thread::spawn(move || {
            let _guard = held.lock().unwrap();
            panic!("simulated poison");
        });
        assert!(holder.join().is_err());
        assert!(file.is_poisoned());

        let mut writer = DualWriter { file: Some(file) };
        writer.write_all(b"still logging").unwrap();
        writer.flush().unwrap();
        assert_eq!(std::fs::read(&path).unwrap(), b"still logging");
        let _ = std::fs::remove_file(&path);
    }
}
