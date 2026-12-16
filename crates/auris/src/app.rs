//! Application wiring: config -> sources -> library -> engine -> web.

use std::net::SocketAddr;
use std::sync::{Arc, RwLock};

use anyhow::{Context, Result};

use auris_library::Library;
use auris_player::{
    AudioOutput, PlayerEngine, all_mix_formats, device_mix_format, ensure_dop_carrier,
};
use auris_sources::SourcesManager;
use auris_updater::{Updater, UpdaterConfig};
use auris_web::{AppState, serve};

use crate::cli::ServeArgs;
use crate::config::AppConfig;

/// Starts the full server (blocks until Ctrl-C).
/// Not mutation-tested: excluded in .cargo/mutants.toml (exclude_re) —
/// a blocking serve loop cannot be unit-tested.
pub async fn run_serve(args: ServeArgs) -> Result<()> {
    // `file` is what may be written back; `config` is what runs (#598)
    let file = AppConfig::load(args.data_dir.clone()).inspect_err(|e| tracing::error!("{e}"))?;
    let mut config = file.clone();
    config.apply_env();

    // overrides: CLI > env > file
    if let Some(p) = args.port {
        config.port = p;
    }
    if let Some(h) = args.host {
        config.host = h;
    }
    let override_device = args.device.clone();
    if let Some(d) = args.device {
        config.audio_device = Some(d);
    }
    if let Some(v) = args.volume {
        config.volume = v.min(100);
    }
    if args.no_auto_update {
        config.auto_update = false;
    }

    // Single instance: if an Auris is already running on this port, we just open
    // the browser on it instead of starting a second server.
    let url = local_url(&config.host, config.port);
    if already_running(config.port) {
        println!("Auris est déjà en cours d'exécution : {url}");
        if !args.no_open {
            open_browser(&url);
        }
        return Ok(());
    }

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
    tracing::info!("{} source(s) configurée(s)", sources.list().len());

    let library = Arc::new(Library::open(&data_dir, sources.clone())?);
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
                let g = st.read().unwrap();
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
    }));
    updater.spawn_background_check();

    // persist the update channel to config.toml on every change via the API (#309)
    let channel_sink_data_dir = data_dir.clone();
    let channel_sink = Arc::new(move |ch: String| {
        persist_update_channel(&channel_sink_data_dir, &ch);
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
    let settings_sink = Arc::new(move |st: &auris_core::Settings| {
        if let Err(e) = AppConfig::update(&sink_data_dir2, |c| c.settings = st.clone()) {
            tracing::warn!("persistance des réglages: {e}");
        }
    });

    // persist the selected DAC + output mode to config.toml, so that
    // output does not follow the Windows default device after a restart
    let sink_data_dir3 = data_dir.clone();
    let player_sink = Arc::new(
        move |device: Option<String>, mode: auris_core::OutputMode| {
            if let Err(e) = AppConfig::update(&sink_data_dir3, |c| {
                c.set_output(device, mode, override_device.as_deref())
            }) {
                tracing::warn!("persistance de la sortie audio: {e}");
            }
        },
    );

    // persist exclusive mode (bit-perfect) to config.toml
    let sink_data_dir4 = data_dir.clone();
    let exclusive_sink = Arc::new(move |on: bool| {
        if let Err(e) = AppConfig::update(&sink_data_dir4, |c| c.audio_exclusive = on) {
            tracing::warn!("persistance du mode exclusif: {e}");
        }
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

    let state = AppState {
        engine: engine.clone(),
        library,
        sources,
        updater,
        started_at: chrono::Utc::now().timestamp(),
        sources_sink: Some(sources_sink),
        channel_sink: Some(channel_sink),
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
        spotify: auris_web::spotify::SpotHub::new(),
        bt: auris_web::bluetooth::BluetoothHub::new(),
        cast: std::sync::Arc::new(auris_web::cast::CastHub::new(engine)),
        oauth: auris_web::oauth::OAuthHub::new(),
        extract: std::sync::Arc::new(auris_web::extract::ExtractHub::default()),
        sessions: Arc::new(RwLock::new(std::collections::HashMap::new())),
    };

    let addr: SocketAddr = format!("{}:{}", config.host, config.port)
        .parse()
        .context("adresse d'écoute invalide (host:port)")?;

    // Spotify Connect: auto-start if enabled in the settings (#24)
    if state.settings.read().unwrap().spotify.enabled {
        *state.bound_addr.write().unwrap() = Some(addr);
        let st = state.clone();
        tokio::spawn(async move {
            if let Err(e) = st.spotify.start(&st).await {
                tracing::warn!("Spotify Connect: démarrage auto impossible: {e}");
            }
        });
    }

    // Bluetooth output: auto-connect trusted devices if enabled (#34, Linux/BlueZ)
    {
        let bt_cfg = state.settings.read().unwrap().bluetooth.clone();
        if bt_cfg.enabled && bt_cfg.auto_connect {
            let st = state.clone();
            tokio::spawn(async move {
                if let Err(e) = st.bt.auto_connect(&st).await {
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
                if !st.settings.read().unwrap().sources.health_check {
                    continue;
                }
                let sources = st.sources.clone();
                for src in sources.list().into_iter().filter(|s| s.enabled) {
                    let id = src.id.clone();
                    let name = src.name.clone();
                    let probe = sources.clone();
                    let handle = tokio::runtime::Handle::current();
                    let h = match tokio::task::spawn_blocking(move || {
                        handle.block_on(probe.probe(&id))
                    })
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

    // MPD server (third-party clients, #80): dedicated TCP port, 0 = disabled.
    if config.mpd_port > 0 {
        let st = state.clone();
        let mpd_port = config.mpd_port;
        tokio::spawn(async move {
            if let Err(e) =
                auris_web::mpd::serve(st, (std::net::Ipv4Addr::UNSPECIFIED, mpd_port).into()).await
            {
                tracing::warn!("serveur MPD: {e}");
            }
        });
    }

    let shutdown = async {
        let _ = tokio::signal::ctrl_c().await;
        tracing::info!("arrêt demandé (Ctrl-C)...");
    };
    tokio::select! {
        r = serve(state, addr) => r.context("serveur web"),
        _ = shutdown => { tracing::info!("au revoir"); Ok(()) }
    }
}

/// Lists detected removable disks (USB), to create a `usb` source.
/// Persists the update channel into `<data_dir>/config.toml` (#309).
pub fn persist_update_channel(data_dir: &std::path::Path, channel: &str) {
    if let Err(e) = AppConfig::update(data_dir, |c| c.update_channel = channel.to_string()) {
        tracing::warn!("persist update_channel: {e}");
    }
}

pub fn list_usb_devices() {
    let mounts = auris_sources::discover_removable();
    if mounts.is_empty() {
        println!("Aucun disque amovible détecté (branchez une clé USB / un disque externe).");
        return;
    }
    for m in mounts {
        println!("{}  ->  {}", m.label, m.path);
    }
    println!("\nAjoutez une source USB depuis l'interface web (Sources & réglages > USB).");
}

/// Lists detected output devices.
pub fn list_audio_devices() {
    let devices = AudioOutput::devices();
    if devices.is_empty() {
        println!("Aucun périphérique de sortie audio détecté.");
        return;
    }
    for d in devices {
        println!(
            "{} {}\n    taux: {:?}\n    I24 (DoP/DSD): {}  f32: {}  canaux max: {}",
            if d.is_default { "*" } else { " " },
            d.name,
            d.sample_rates,
            d.supports_i24,
            d.supports_f32,
            d.max_channels
        );
    }
    // On Windows, each endpoint's WASAPI mix format is what the audio
    // engine actually sends to the DAC in shared mode (cpal): a DoP stream
    // must be at this rate to arrive intact (DoP markers).
    let mix_formats = all_mix_formats();
    if !mix_formats.is_empty() {
        println!("Mix formats WASAPI (Default Format):");
        for (name, mix) in mix_formats {
            println!("    {name}: {mix}");
        }
    }
}

/// Writes the DAC's WASAPI "Default Format" as 24-bit PCM at the DoP carrier
/// (Windows only; no-op elsewhere). Run while idle — no playback
/// in progress — so the write persists in the registry; the audio engine
/// adopts it on the next DAC replug / service restart.
pub fn setup_dop_format(rate: u32, device: Option<String>) -> Result<()> {
    let name = device.as_deref();
    match ensure_dop_carrier(name, rate) {
        Ok(true) => println!(
            "Default Format ecrit en 24 bits / {rate} Hz pour {name:?} — rebranchez le DAC USB ou redemarrez le service audio Windows pour l'appliquer."
        ),
        Ok(false) => println!(
            "Default Format deja en {rate} Hz / 24 bits PCM (ou plateforme non concernee)."
        ),
        Err(e) => return Err(anyhow::anyhow!(e)),
    }
    if let Some(mix) = device_mix_format(name) {
        println!("mix format actuel du device: {mix}");
    }
    Ok(())
}

/// `true` if the current binary is a development build (`…/target/debug/…`),
/// which a GitHub release must never auto-replace (#206).
fn exe_is_dev_build(path: &std::path::Path) -> bool {
    path.components().any(|c| c.as_os_str() == "target")
}

/// Checks and applies an update.
pub fn run_update(auto: bool) -> Result<()> {
    // Channel + current build read from config.toml / env, like the server (#201).
    let mut config = AppConfig::load(None)?;
    config.apply_env();
    let updater = Updater::new(UpdaterConfig {
        repo_owner: config.repo_owner.clone(),
        repo_name: config.repo_name.clone(),
        bin_name: "auris".into(),
        current_version: env!("CARGO_PKG_VERSION").into(),
        auto_check: false,
        channel: auris_updater::UpdateChannel::parse(&config.update_channel),
        build_unix: env!("AURIS_BUILD_UNIX").parse().unwrap_or(0),
        current_git: env!("AURIS_GIT_DESCRIBE").into(),
    });
    let info = updater.check().context("vérification des mises à jour")?;
    println!(
        "version courante: {} — dernière release ({}): {} ({})",
        info.current_version,
        info.channel,
        info.latest_version,
        if info.update_available {
            "mise à jour disponible"
        } else {
            "à jour"
        }
    );
    if let Some(url) = &info.release_url {
        println!("release: {url}");
    }
    // A build run from source does not self-replace: updating a dev build
    // goes through `git pull` + `cargo build` (#206).
    let exe = std::env::current_exe().context("binaire courant introuvable")?;
    if exe_is_dev_build(&exe) {
        println!(
            "build de développement détecté ({}) — mettez à jour depuis les sources : `git pull` puis `cargo build` (les releases GitHub ne remplacent que les binaires installés).",
            exe.display()
        );
        return Ok(());
    }
    if info.update_available && !auto {
        println!("Lancement avec --auto pour appliquer la mise à jour.");
        return Ok(());
    }
    if info.update_available {
        let res = updater.update().context("application de la mise à jour")?;
        println!(
            "→ {} (redémarrez Auris pour utiliser la nouvelle version)",
            res.latest_version
        );
    }
    Ok(())
}

// ---------- easy launch (double-click, single instance) ----------

/// Local URL reachable from the host machine (0.0.0.0 -> 127.0.0.1).
pub fn local_url(host: &str, port: u16) -> String {
    let h = match host {
        "" | "0.0.0.0" | "::" | "[::]" => "127.0.0.1",
        other => other,
    };
    format!("http://{h}:{port}/")
}

/// `true` if an Auris server already answers on 127.0.0.1:port.
pub fn already_running(port: u16) -> bool {
    use std::io::{Read, Write};
    let mut stream = match std::net::TcpStream::connect(("127.0.0.1", port)) {
        Ok(s) => s,
        Err(_) => return false,
    };
    let _ = stream.set_read_timeout(Some(std::time::Duration::from_millis(800)));
    let req = b"GET /api/system/info HTTP/1.0\r\nHost: localhost\r\n\r\n";
    if stream.write_all(req).is_err() {
        return false;
    }
    let mut buf = Vec::new();
    let _ = stream.read_to_end(&mut buf);
    let text = String::from_utf8_lossy(&buf);
    text.contains("Auris")
}

/// (program, arguments) to open a URL in the default browser.
pub fn browser_cmd(url: &str) -> (String, Vec<String>) {
    if cfg!(target_os = "windows") {
        (
            "cmd".into(),
            vec!["/C".into(), "start".into(), "".into(), url.into()],
        )
    } else if cfg!(target_os = "macos") {
        ("open".into(), vec![url.into()])
    } else {
        ("xdg-open".into(), vec![url.into()])
    }
}

/// Opens the web UI in the default browser (non-blocking).
pub fn open_browser(url: &str) {
    let (prog, args) = browser_cmd(url);
    let _ = std::process::Command::new(prog).args(args).spawn();
}

/// Contents of the autostart .vbs (hidden window).
pub fn vbs_content(exe: &str) -> String {
    format!("CreateObject(\"Wscript.Shell\").Run \"\"\"{exe}\"\" serve\", 0, False\r\n")
}

/// PowerShell script creating the Desktop shortcut (.lnk).
pub fn ps_lnk_script(exe: &str, lnk: &str) -> String {
    format!(
        "$s = New-Object -ComObject WScript.Shell; \
         $l = $s.CreateShortcut('{lnk}'); \
         $l.TargetPath = '{exe}'; \
         $l.Arguments = 'serve'; \
         $l.WorkingDirectory = '{work}'; \
         $l.Save()",
        work = std::path::Path::new(exe)
            .parent()
            .map(|p| p.to_string_lossy().into_owned())
            .unwrap_or_default()
    )
}

/// Installs a Desktop shortcut + a Windows startup launch.
/// On other OSes, prints the manual procedure.
pub fn install_shortcut() -> Result<()> {
    let exe = std::env::current_exe().context("chemin du binaire courant")?;
    let exe_s = exe.to_string_lossy().into_owned();
    if cfg!(target_os = "windows") {
        let appdata = std::env::var("APPDATA").context("variable APPDATA introuvable")?;
        let startup = std::path::Path::new(&appdata)
            .join("Microsoft/Windows/Start Menu/Programs/Startup/Auris.vbs");
        std::fs::write(&startup, vbs_content(&exe_s)).context("ecriture du .vbs de demarrage")?;
        let lnk = std::env::var("USERPROFILE")
            .map(|p| format!("{p}/Desktop/Auris.lnk"))
            .unwrap_or_else(|_| "Auris.lnk".to_string());
        let ps = ps_lnk_script(&exe_s, &lnk);
        let status = std::process::Command::new("powershell")
            .args(["-NoProfile", "-Command", &ps])
            .status()
            .context("lancement de PowerShell")?;
        if status.success() {
            println!("Raccourci Bureau cree: {lnk}");
        } else {
            println!("Raccourci Bureau non cree (PowerShell a echoue) — script:\n{ps}");
        }
        println!(
            "Lancement au demarrage de Windows installe: {}",
            startup.display()
        );
        println!("Double-cliquez sur le raccourci Bureau : le navigateur s'ouvre automatiquement.");
    } else {
        println!("Raccourci automatique non supporte sur cet OS. Procedure manuelle:");
        println!("  - lancez `{exe_s} serve` (le navigateur s'ouvre tout seul),");
        println!(
            "  - creez un raccourci vers ce binaire dans votre session (systemd, .desktop, etc.)."
        );
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::{Read, Write};

    #[test]
    fn local_url_remplace_wildcard_par_loopback() {
        assert_eq!(local_url("0.0.0.0", 3000), "http://127.0.0.1:3000/");
        assert_eq!(local_url("::", 8080), "http://127.0.0.1:8080/");
        assert_eq!(local_url("192.168.1.10", 3000), "http://192.168.1.10:3000/");
    }

    #[test]
    fn already_running_detecte_auris_ou_pas() {
        // closed port -> false
        assert!(!already_running(1));
        // HTTP server that answers "Auris" -> true
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let port = listener.local_addr().unwrap().port();
        std::thread::spawn(move || {
            for mut s in listener.incoming().flatten() {
                let mut buf = [0u8; 512];
                let _ = s.read(&mut buf);
                let _ = s.write_all(
                    b"HTTP/1.0 200 OK\r\nContent-Type: application/json\r\n\r\n{\"name\":\"Auris\"}"
                );
            }
        });
        assert!(already_running(port));
        // HTTP server that does not answer "Auris" -> false
        let listener2 = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let port2 = listener2.local_addr().unwrap().port();
        std::thread::spawn(move || {
            for mut s in listener2.incoming().flatten() {
                let mut buf = [0u8; 512];
                let _ = s.read(&mut buf);
                let _ = s.write_all(b"HTTP/1.0 200 OK\r\n\r\n{\"name\":\"autre\"}");
            }
        });
        assert!(!already_running(port2));
    }

    #[test]
    fn browser_cmd_contient_l_url() {
        let (prog, args) = browser_cmd("http://127.0.0.1:3000/");
        assert!(!prog.is_empty());
        assert!(args.contains(&"http://127.0.0.1:3000/".to_string()));
    }

    #[test]
    fn exe_is_dev_build_detecte_le_dossier_target() {
        // "/" separators are valid on Windows and Unix ("\" is not on Unix)
        assert!(exe_is_dev_build(std::path::Path::new(
            "C:/Users/x/repo/target/debug/auris.exe"
        )));
        assert!(exe_is_dev_build(std::path::Path::new(
            "/home/x/repo/target/release/auris"
        )));
        assert!(!exe_is_dev_build(std::path::Path::new(
            "C:/Program Files/Auris/auris.exe"
        )));
        assert!(!exe_is_dev_build(std::path::Path::new("/usr/bin/auris")));
    }

    #[test]
    fn vbs_et_lnk_contiennent_le_chemin_exe() {
        let vbs = vbs_content("C:\\apps\\auris.exe");
        assert!(vbs.contains("C:\\apps\\auris.exe"));
        assert!(vbs.contains("serve"));
        let ps = ps_lnk_script("C:\\apps\\auris.exe", "C:\\Users\\x\\Desktop\\Auris.lnk");
        assert!(ps.contains("TargetPath = 'C:\\apps\\auris.exe'"));
        assert!(ps.contains("Auris.lnk"));
        assert!(ps.contains("serve"));
    }
}
