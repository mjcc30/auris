//! Application wiring: config -> sources -> library -> engine -> web.

use std::sync::{Arc, RwLock};

use anyhow::{Context, Result};

use auris_library::Library;
use auris_player::PlayerEngine;
use auris_sources::SourcesManager;
use auris_updater::{Updater, UpdaterConfig};
use auris_web::{AppState, serve};

use auris_core::{RwLockExt, contain_async};

use crate::cli::ServeArgs;
use crate::config::AppConfig;
use crate::launch::{already_running, local_url, open_browser};
use crate::reload::{Reloader, server_control};
use crate::restore;

/// Starts the full server (blocks until Ctrl-C).
/// Not mutation-tested: excluded in .cargo/mutants.toml (exclude_re) —
/// a blocking serve loop cannot be unit-tested.
pub async fn run_serve(args: ServeArgs) -> Result<()> {
    // `file` is what may be written back; `config` is what runs (#598)
    let load = || -> Result<_> {
        let file = AppConfig::load(args.data_dir.clone())?;
        let mut config = file.clone();
        config.apply_env();
        // overrides: CLI > env > file
        args.apply_to(&mut config);
        Ok((file, config))
    };
    let (mut file, mut config) = load()?;
    let override_device = args.device.clone();

    // Single instance: if an Auris is already running on this port, we just open
    // the browser on it instead of starting a second server.
    let url = local_url(&config.host, config.port);
    if already_running(config.port) {
        println!("Auris est déjà en cours d'exécution : {url}");
        tracing::warn!("another Auris server already answers on {url}: not started");
        if !args.no_open {
            open_browser(&url);
        }
        return Ok(());
    }

    // before AURIS_DATA_DIR is set below
    let start_dir = crate::config::start_dir(args.data_dir.clone());
    // not earlier: a running Auris may be in the middle of a restore
    if restore::finish_config(&start_dir) {
        (file, config) = load()?;
    }
    let reloader = Arc::new(Reloader::new(args.clone(), config.clone()));

    let data_dir = config.resolve_data_dir();
    std::fs::create_dir_all(&data_dir).context("création du data-dir")?;
    // Export the resolved data-dir (--data-dir or default) for the sub-crates that
    // read it via env, e.g. the YouTube source #87 finds `<data_dir>/bin/yt-dlp`
    // installed from the settings (#200) without setting AURIS_YTDLP.
    unsafe { std::env::set_var("AURIS_DATA_DIR", &data_dir) };
    if !config.config_path().exists() {
        let mut first = file;
        first.location = Some(data_dir.clone());
        // Free sources built in by default on first run (#84, #85, #87):
        // Internet Archive (free audio) + Deezer (30 s previews) + YouTube (via yt-dlp),
        // no account required.
        for (id, name, kind) in [
            (
                "archive",
                "Internet Archive",
                auris_core::SourceKind::Archive,
            ),
            (
                "deezer",
                "Deezer · extraits 30 s",
                auris_core::SourceKind::Deezer,
            ),
            (
                "youtube",
                "YouTube (via yt-dlp)",
                auris_core::SourceKind::Youtube {
                    quality: "auto".to_string(),
                    music_only: true,
                },
            ),
        ] {
            if !first.sources.iter().any(|s| s.id == id) {
                first.sources.push(auris_core::Source {
                    id: id.into(),
                    name: name.into(),
                    kind,
                    enabled: true,
                });
            }
        }
        // Jamendo (CC): source added disabled — it requires a personal client_id
        // (free, developer.jamendo.com) to fill in config.toml (#86).
        if !first.sources.iter().any(|s| s.id == "jamendo") {
            first.sources.push(auris_core::Source {
                id: "jamendo".into(),
                name: "Jamendo · CC (client_id requis)".into(),
                kind: auris_core::SourceKind::Jamendo { client_id: None },
                enabled: false,
            });
        }
        first.save().context("écriture de la config par défaut")?;
        config.sources = first.sources;
        tracing::info!("config créée: {}", config.config_path().display());
    }
    // the file may contain SMB passwords
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let _ =
            std::fs::set_permissions(config.config_path(), std::fs::Permissions::from_mode(0o600));
    }

    tracing::info!("data-dir: {}", data_dir.display());

    let sources = Arc::new(SourcesManager::with_data_dir(
        config.sources.clone(),
        Some(data_dir.clone()),
    )?);
    sources.set_stream_cache_enabled(config.settings.playback.stream_cache_enabled);
    sources.set_stream_order(config.settings.sources.effective_stream_order());
    tracing::info!("{} source(s) configurée(s)", sources.list().len());

    let library = Arc::new(Library::open(&data_dir, sources.clone())?);
    restore::finish_user_data(&start_dir, &data_dir, &library)?;
    tracing::info!("bibliothèque: {} pistes indexées", library.track_count());

    let settings = Arc::new(RwLock::new(config.settings.clone()));

    let engine = PlayerEngine::start(
        sources.clone(),
        config.audio_device.clone(),
        config.volume,
        config.audio_exclusive,
    );
    engine.apply_playback(&config.settings.playback);
    // CamillaDSP bridge (#82): probes the instance and delegates output if enabled.
    engine.apply_camilla(&config.settings.camilla);
    // Queue kept across restarts and updates (#837): restored paused.
    let queue_saver =
        auris_player::queue_store::restore(&engine, data_dir.join("queue.json"), |t| {
            // a conversion of the library can have merged it with another record
            // of the same file (#1166)
            match library.track(&t.id) {
                Some(_) => None,
                None => library.get_by_uri(&t.uri).map(|known| known.id),
            }
        });
    // Hardware remote control (#43): GPIO buttons + IR receiver (lircd),
    // spawns one thread per interface configured in [settings.hardware].
    crate::remote::spawn(engine.as_ref().clone(), &config.settings.hardware);
    // R128 loudness normalization (#37): static gain per track, read from the
    // library cache at each track start.
    {
        let lib = library.clone();
        let st = settings.clone();
        engine.set_loudness_lookup(Some(Arc::new(move |uri: &str| {
            let (on, target) = {
                let g = st.read_or_recover();
                (g.playback.loudness, g.playback.loudness_target_lufs)
            };
            if !on {
                return None;
            }
            let track = lib.get_by_uri(uri)?;
            let lufs = lib.loudness_get(&track.id)?;
            Some(auris_player::gain_for_target(lufs, target))
        })));
    }
    // Resolved copy of a playing Spotify track (#833): plain reads of the
    // match memory (chosen copy, then search cache), no network.
    {
        let sources = sources.clone();
        engine.set_resolved_lookup(Some(Arc::new(move |uri: &str| sources.resolved_copy(uri))));
    }
    // Persistent output mode ("local" / "browser"): restored as-is at
    // startup so it does not fall back to the Windows default.
    if let Some(mode_str) = &config.output_mode {
        if let Some(m) = auris_core::OutputMode::parse(mode_str) {
            engine.set_output_mode(m);
        } else {
            tracing::warn!("output_mode inconnu dans config.toml: {mode_str}");
        }
    }

    let updater = Arc::new(Updater::new(UpdaterConfig {
        repo_owner: config.repo_owner.clone(),
        repo_name: config.repo_name.clone(),
        bin_name: "auris".into(),
        current_version: env!("CARGO_PKG_VERSION").into(),
        auto_check: config.auto_update,
        // Update channel (#201) + current build for the nightly comparison.
        channel: auris_updater::UpdateChannel::parse(&config.update_channel),
        build_unix: env!("AURIS_BUILD_UNIX").parse().unwrap_or(0),
        // #380: nightly sha comparison against the rolling release label.
        current_git: env!("AURIS_GIT_DESCRIBE").into(),
        commit_unix: env!("AURIS_COMMIT_UNIX").parse().ok(),
    }));
    updater.spawn_background_check();
    // before the process ends: an orderly stop, or a restart after an update
    let save_state = {
        let (queue, library) = (queue_saver, library.clone());
        Arc::new(move || {
            if let Some(q) = &queue {
                q.save_now();
            }
            if let Err(e) = library.flush() {
                tracing::warn!("library not flushed: {e}");
            }
        })
    };
    {
        let save = save_state.clone();
        updater.set_before_restart(move || save());
    }

    // persist the update channel to config.toml on every change via the API (#309)
    let channel_sink_data_dir = data_dir.clone();
    let running = reloader.clone();
    let channel_sink = Arc::new(move |ch: String| {
        persist_update_channel(&channel_sink_data_dir, &ch);
        running.note(|c| c.update_channel = ch);
    });

    // persist sources to config.toml on every change via the API
    let sink_data_dir = data_dir.clone();
    let sources_sink = Arc::new(move |list: Vec<auris_core::Source>| {
        if let Err(e) = AppConfig::update(&sink_data_dir, |c| c.sources = list) {
            tracing::warn!("persistance des sources: {e}");
        }
    });

    // persist settings to config.toml on every change via the API
    let sink_data_dir2 = data_dir.clone();
    let running = reloader.clone();
    let settings_sink = Arc::new(move |st: &auris_core::Settings| {
        if let Err(e) = running.save_settings(&sink_data_dir2, st) {
            tracing::warn!("persistance des réglages: {e}");
        }
    });

    // persist the selected DAC + output mode to config.toml, so that
    // output does not follow the Windows default device after a restart
    let sink_data_dir3 = data_dir.clone();
    let running = reloader.clone();
    let player_sink = Arc::new(
        move |device: Option<String>, mode: auris_core::OutputMode| {
            running.note(|c| c.set_output(device.clone(), mode, override_device.as_deref()));
            if let Err(e) = AppConfig::update(&sink_data_dir3, |c| {
                c.set_output(device, mode, override_device.as_deref())
            }) {
                tracing::warn!("persistance de la sortie audio: {e}");
            }
        },
    );

    // persist exclusive mode (bit-perfect) to config.toml
    let sink_data_dir4 = data_dir.clone();
    let running = reloader.clone();
    let exclusive_sink = Arc::new(move |on: bool| {
        running.note(|c| c.audio_exclusive = on);
        if let Err(e) = AppConfig::update(&sink_data_dir4, |c| c.audio_exclusive = on) {
            tracing::warn!("persistance du mode exclusif: {e}");
        }
    });

    // validate and atomically restore config.toml from a backup ZIP under the shared lock (#702)
    let sink_data_dir5 = data_dir.clone();
    let running = reloader.clone();
    let config_restore_sink = Arc::new(move |bytes: &[u8]| {
        running
            .restore_config(&sink_data_dir5, bytes)
            .map_err(|e| format!("{e:#}"))
    });

    // after a successful CD rip, rescan the library (#27)
    let rip_lib = library.clone();
    let ripcd = {
        let hub = auris_web::ripcd::RipCdHub::new();
        hub.set_on_finished(move |ok| {
            if ok {
                let lib = rip_lib.clone();
                std::thread::spawn(move || {
                    let _ = lib.scan_all();
                });
            }
        });
        hub
    };

    // stop and reload from the `auris` command line (#896)
    let stop = Arc::new(tokio::sync::Notify::new());

    let state = AppState {
        control: Some(server_control(reloader, stop.clone())),
        engine: engine.clone(),
        library,
        sources,
        updater,
        started_at: chrono::Utc::now().timestamp(),
        sources_sink: Some(sources_sink),
        channel_sink: Some(channel_sink),
        config_restore_sink: Some(config_restore_sink),
        settings,
        settings_sink: Some(settings_sink),
        player_sink: Some(player_sink),
        exclusive_sink: Some(exclusive_sink),
        device_lister: None,
        ext_http: None,
        data_dir: data_dir.clone(),
        power_control: config.power_control,
        power_ops: None,
        log_path: Some(data_dir.join("logs").join("auris.log")),
        alarms: Arc::new(std::sync::Mutex::new(auris_core::AlarmState::default())),
        mb_cache: Arc::new(std::sync::Mutex::new(None)),
        bound_addr: Arc::new(RwLock::new(None)),
        multiroom: Arc::new(auris_web::MultiroomHub::new(
            data_dir.clone(),
            auris_web::peer_id(&data_dir),
        )),
        plugins: Arc::new(auris_plugins::PluginHost::new(&data_dir)),
        plugin_fetch: None,
        theme_fetch: None,
        socketio: auris_web::socketio::SocketIoHub::new(),
        ripcd,
        recorder: auris_web::recorder::RecorderHub::new(),
        downloads: Arc::new(auris_web::downloads::DownloadsHub::new(&data_dir)),
        health: Arc::new(auris_web::source_health::HealthHub::new(&data_dir)),
        flow: Arc::new(std::sync::Mutex::new(None)),
        mpd: Default::default(),
        spotify: auris_web::spotify::SpotHub::new(),
        bt: auris_web::bluetooth::BluetoothHub::new(),
        cast: std::sync::Arc::new(auris_web::cast::CastHub::new(engine)),
        oauth: auris_web::oauth::OAuthHub::new(),
        extract: std::sync::Arc::new(auris_web::extract::ExtractHub::default()),
        sessions: Arc::new(RwLock::new(std::collections::HashMap::new())),
        live: Default::default(),
        tailscale: Arc::new(auris_sources::tailscale::daemon::TailscaleDaemon::new(
            data_dir.clone(),
        )),
    };

    let addr = config.listen_addr()?;

    // Rootless tailscaled supervised by Auris (#886): restarted at boot when
    // its managed state exists, unless a system daemon answers on the
    // default socket (Auris never starts a second daemon then).
    if auris_sources::tailscale::daemon::managed_state_exists(&data_dir) {
        let cli = auris_sources::tailscale::cli_candidates(&data_dir);
        let daemon = auris_sources::tailscale::daemon_candidates(&data_dir);
        if let Err(e) = state.tailscale.ensure_started(&cli, &daemon).await {
            tracing::warn!("managed tailscaled: start failed: {e}");
        }
    }

    // Spotify Connect: auto-start when an enabled source exists (#24, #737).
    // The configuration lives in the Sources since #737: reading
    // `settings.spotify.enabled` here would never fire, the migration resets
    // that section.
    if auris_web::spotify::enabled_spotify_settings(&state.sources.list()).is_some() {
        *state.bound_addr.write_or_recover() = Some(addr);
        let st = state.clone();
        tokio::spawn(async move {
            // runs at each start: a panic that stopped Auris would come back (#1129)
            let started = contain_async(st.spotify.start(&st)).await;
            if let Err(e) = started.unwrap_or_else(|e| Err(e.into())) {
                tracing::warn!("Spotify Connect: démarrage auto impossible: {e}");
            }
        });
    }

    // Bluetooth output: auto-connect trusted devices if enabled (#34, Linux/BlueZ)
    {
        let bt_cfg = state.settings.read_or_recover().bluetooth.clone();
        if bt_cfg.enabled && bt_cfg.auto_connect {
            let st = state.clone();
            tokio::spawn(async move {
                let connected = contain_async(st.bt.auto_connect(&st)).await;
                if let Err(e) = connected.unwrap_or_else(|e| Err(e.into())) {
                    tracing::warn!("Bluetooth auto-connect impossible: {e}");
                }
            });
        }
    }

    // Periodic source health probe (#117): every 30 min, only
    // if enabled in Settings > Sources (re-read each cycle, hot-reloadable).
    {
        let st = state.clone();
        tokio::spawn(async move {
            loop {
                tokio::time::sleep(std::time::Duration::from_secs(60)).await;
                if !st.settings.read_or_recover().sources.health_check {
                    continue;
                }
                let sources = st.sources.clone();
                for src in sources.list().into_iter().filter(|s| s.enabled) {
                    let id = src.id.clone();
                    let name = src.name.clone();
                    let probe = sources.clone();
                    let handle = tokio::runtime::Handle::current();
                    let h = match auris_sources::blocking(move || handle.block_on(probe.probe(&id)))
                        .await
                    {
                        Ok(h) => h,
                        Err(e) => {
                            tracing::warn!("sonde source « {name} » interrompue: {e}");
                            continue;
                        }
                    };
                    if h.ok {
                        tracing::debug!(
                            "sonde source « {name} » OK ({} ms)",
                            h.latency_ms.unwrap_or(0)
                        );
                    } else {
                        tracing::warn!("sonde source « {name} » HS: {}", h.detail);
                    }
                    st.health.record(h);
                }
                tokio::time::sleep(std::time::Duration::from_secs(30 * 60)).await;
            }
        });
    }

    // Auto-open the browser once the server is ready.
    if !args.no_open {
        let u = url.clone();
        let port = config.port;
        std::thread::spawn(move || {
            for _ in 0..150 {
                if std::net::TcpStream::connect(("127.0.0.1", port)).is_ok() {
                    open_browser(&u);
                    return;
                }
                std::thread::sleep(std::time::Duration::from_millis(100));
            }
        });
    }

    // MPD server (third-party clients, #80): dedicated TCP port, opened and
    // closed by its switch (#1087).
    let mpd_port = match config.mpd_port {
        0 => auris_core::DEFAULT_MPD_PORT,
        port => port,
    };
    state
        .mpd
        .listen_on((std::net::Ipv4Addr::UNSPECIFIED, mpd_port).into());
    state.apply_mpd(config.settings.network.mpd_server);

    let tailscale = state.tailscale.clone();
    let shutdown = async move {
        let why = tokio::select! {
            why = stop_requested() => why,
            _ = stop.notified() => "auris stop",
        };
        tracing::info!("arrêt demandé ({why})...");
        save_state();
        // The supervised rootless tailscaled stops with Auris (#886).
        tailscale.stop().await;
    };
    // where `auris stop|reload|…` finds this server (#896)
    let _listening = crate::control::Listening::record(&start_dir, addr);
    tokio::select! {
        r = serve(state, addr) => r.context("serveur web"),
        _ = shutdown => { tracing::info!("au revoir"); Ok(()) }
    }
}

/// Waits for Ctrl-C, or SIGTERM on Unix (systemd stop, #837).
pub(crate) async fn stop_requested() -> &'static str {
    #[cfg(unix)]
    if let Ok(mut term) = tokio::signal::unix::signal(tokio::signal::unix::SignalKind::terminate())
    {
        return tokio::select! {
            _ = tokio::signal::ctrl_c() => "Ctrl-C",
            _ = term.recv() => "SIGTERM",
        };
    }
    let _ = tokio::signal::ctrl_c().await;
    "Ctrl-C"
}

/// Persists the update channel into `<data_dir>/config.toml` (#309).
pub fn persist_update_channel(data_dir: &std::path::Path, channel: &str) {
    if let Err(e) = AppConfig::update(data_dir, |c| c.update_channel = channel.to_string()) {
        tracing::warn!("persist update_channel: {e}");
    }
}
