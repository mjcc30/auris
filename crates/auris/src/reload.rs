//! `auris reload` on the server side (#896): config.toml read again and
//! compared with what runs; what can change live is applied, the rest is named.

use std::collections::BTreeSet;
use std::path::Path;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use auris_core::{MutexExt, ReloadReport, RwLockExt, Settings, Source, StopReply};
use auris_web::{AppState, ServerControl};
use toml::{Table, Value};

use crate::cli::ServeArgs;
use crate::config::{AppConfig, start_dir};

/// Time left to the HTTP reply of `stop` before the server goes away.
const REPLY_DELAY: Duration = Duration::from_millis(100);

/// What the server was started with, kept up to date with what the API changed.
pub(crate) struct Reloader {
    args: ServeArgs,
    /// Settings and sources live in [`AppState`]: theirs here are the ones of
    /// the startup, except `network.mpd_server`, which follows the switch.
    /// Never held while waiting for the settings: a save holds them.
    running: Mutex<AppConfig>,
    /// `AURIS_DATA_DIR` was set by the user, and wins over the file.
    data_dir_from_env: bool,
}

/// The two actions offered to the `auris` command line.
pub(crate) fn server_control(
    reloader: Arc<Reloader>,
    stop: Arc<tokio::sync::Notify>,
) -> ServerControl {
    let args = reloader
        .args
        .restart_argv(&reloader.running.lock_or_recover());
    ServerControl {
        stop: Arc::new(move || {
            let stop = stop.clone();
            tokio::spawn(async move {
                tokio::time::sleep(REPLY_DELAY).await;
                stop.notify_one();
            });
            StopReply {
                pid: std::process::id(),
                args: args.clone(),
            }
        }),
        reload: Arc::new(move |state| reloader.reload(state)),
    }
}

impl Reloader {
    /// `running`: config.toml with the environment and `args` applied. To be
    /// called before `run_serve` exports `AURIS_DATA_DIR` itself.
    pub(crate) fn new(mut args: ServeArgs, running: AppConfig) -> Self {
        args.data_dir = Some(start_dir(args.data_dir));
        Reloader {
            args,
            running: Mutex::new(running),
            data_dir_from_env: std::env::var_os("AURIS_DATA_DIR").is_some(),
        }
    }

    /// Records a value the API changed live.
    pub(crate) fn note(&self, change: impl FnOnce(&mut AppConfig)) {
        change(&mut self.running.lock_or_recover());
    }

    /// Persists the settings the API changed. Only switching MPD on replaces
    /// `mpd_port = 0`: written by hand and not loaded yet, it must survive the
    /// other settings (#1087).
    pub(crate) fn save_settings(&self, dir: &Path, settings: &Settings) -> anyhow::Result<()> {
        let mut running = self.running.lock_or_recover();
        let mpd = settings.network.mpd_server;
        let switched_on = mpd && !running.settings.network.mpd_server;
        AppConfig::update(dir, |c| {
            c.settings = settings.clone();
            if switched_on {
                c.give_mpd_a_port();
            }
        })?;
        running.settings.network.mpd_server = mpd;
        if switched_on {
            running.give_mpd_a_port();
        }
        Ok(())
    }

    /// See [`AppConfig::restore_toml`].
    pub(crate) fn restore_config(&self, dir: &Path, bytes: &[u8]) -> anyhow::Result<bool> {
        let mpd_off = AppConfig::restore_toml(dir, bytes)?;
        if mpd_off {
            self.note(|c| c.settings.network.mpd_server = false);
        }
        Ok(mpd_off)
    }

    /// Nothing is applied when config.toml is missing, unreadable or invalid.
    /// config.toml is never written: the user is editing it.
    fn reload(&self, state: &AppState) -> Result<ReloadReport, String> {
        let mut new =
            AppConfig::reread(self.args.data_dir.clone()).map_err(|e| format!("{e:#}"))?;
        let data_dir = new.data_dir.clone();
        new.apply_env();
        if !self.data_dir_from_env {
            new.data_dir = data_dir;
        }
        self.args.apply_to(&mut new);
        new.validate().map_err(|e| format!("{e:#}"))?;

        let running = self.running.lock_or_recover().clone();
        let sources = state.sources.list();
        let settings = state.settings.read_or_recover().clone();
        let mut live = running.clone();
        live.settings = settings.clone();
        // read once, at startup: compared with what the startup read
        live.settings.hardware = running.settings.hardware.clone();

        let mut report = ReloadReport::default();
        for key in changed_keys(&live, &new)? {
            if applies_live(&key) {
                report.applied.push(key);
            } else {
                report.restart_required.push(key);
            }
        }
        report
            .applied
            .extend(changed_sources(&sources, &new.sources));

        // the only step that can fail comes first
        if sources != new.sources {
            state
                .apply_sources(new.sources)
                .map_err(|e| format!("sources : {e}"))?;
        }
        let mpd_server = new.settings.network.mpd_server;
        if settings != new.settings {
            state.apply_settings(new.settings);
        }
        if running.update_channel != new.update_channel {
            let channel = auris_updater::UpdateChannel::parse(&new.update_channel);
            state.updater.set_channel(channel);
        }
        self.note(|c| {
            c.settings.network.mpd_server = mpd_server;
            c.update_channel = new.update_channel;
        });
        tracing::info!(
            "config.toml reloaded: applied {:?}, restart required for {:?}",
            report.applied,
            report.restart_required
        );
        Ok(report)
    }
}

/// `true` when a changed key takes effect without a restart. The listening
/// address, the data directory and the audio output are among those that do not.
fn applies_live(key: &str) -> bool {
    // the GPIO and infrared listeners start with the server
    let hardware = key == "settings.hardware" || key.starts_with("settings.hardware.");
    key == "update_channel" || (key.starts_with("settings.") && !hardware)
}

/// Dotted keys whose values differ, sources aside.
fn changed_keys(old: &AppConfig, new: &AppConfig) -> Result<Vec<String>, String> {
    let table = |c: &AppConfig| {
        let mut table = Table::try_from(c).map_err(|e| e.to_string())?;
        table.remove("sources");
        Ok::<_, String>(table)
    };
    let mut keys = Vec::new();
    diff("", &table(old)?, &table(new)?, &mut keys);
    Ok(keys)
}

fn diff(prefix: &str, old: &Table, new: &Table, keys: &mut Vec<String>) {
    let names: BTreeSet<&String> = old.keys().chain(new.keys()).collect();
    for name in names {
        match (old.get(name), new.get(name)) {
            (Some(Value::Table(a)), Some(Value::Table(b))) => {
                diff(&format!("{prefix}{name}."), a, b, keys);
            }
            (a, b) if a != b => keys.push(format!("{prefix}{name}")),
            _ => {}
        }
    }
}

/// `sources.<id>` for each source added, changed or removed; `sources` when
/// only their order did.
fn changed_sources(old: &[Source], new: &[Source]) -> Vec<String> {
    let changed = |s: &&Source, other: &[Source]| !other.contains(s);
    let ids: BTreeSet<&str> = old
        .iter()
        .filter(|s| changed(s, new))
        .chain(new.iter().filter(|s| changed(s, old)))
        .map(|s| s.id.as_str())
        .collect();
    if ids.is_empty() && old != new {
        return vec!["sources".into()];
    }
    ids.into_iter().map(|id| format!("sources.{id}")).collect()
}

#[cfg(test)]
#[path = "reload_tests.rs"]
mod tests;
