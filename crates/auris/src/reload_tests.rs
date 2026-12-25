//! Tests of the config.toml reload (#896).

use std::path::PathBuf;
use std::sync::atomic::{AtomicUsize, Ordering};

use auris_core::Track;
use auris_library::Library;
use auris_player::PlayerEngine;
use auris_sources::SourcesManager;
use auris_updater::{UpdateChannel, Updater, UpdaterConfig};

use super::*;

/// A server started on its own config.toml, as `run_serve` does.
struct Fixture {
    dir: PathBuf,
    state: AppState,
    reloader: Reloader,
    _env: Box<dyn std::any::Any>,
}

impl Fixture {
    fn new(args: ServeArgs) -> Self {
        let env = crate::config::TEST_ENV
            .read()
            .unwrap_or_else(|e| e.into_inner());
        Self::with_env(args, env)
    }

    /// `env`: guard of `TEST_ENV`, held as long as the server.
    fn with_env(args: ServeArgs, env: impl std::any::Any) -> Self {
        static SEQ: AtomicUsize = AtomicUsize::new(0);
        let n = SEQ.fetch_add(1, Ordering::Relaxed);
        let dir = std::env::temp_dir().join(format!("auris-reload-{}-{n}", std::process::id()));
        std::fs::create_dir_all(dir.join("music")).unwrap();
        let mut config = AppConfig {
            location: Some(dir.clone()),
            ..Default::default()
        };
        config.sources = vec![local("nas", &dir), local("usb", &dir)];
        config.save().unwrap();

        let args = ServeArgs {
            data_dir: Some(dir.clone()),
            ..args
        };
        args.apply_to(&mut config);
        let sources = Arc::new(SourcesManager::new(config.sources.clone()).unwrap());
        let library = Arc::new(Library::open(&dir.join("db"), sources.clone()).unwrap());
        let engine = PlayerEngine::start(sources.clone(), None, 80, false);
        let updater = Arc::new(Updater::new(UpdaterConfig::default()));
        let state = AppState::new(engine, library, sources, updater, dir.clone());
        *state.settings.write().unwrap() = config.settings.clone();
        Fixture {
            dir,
            state,
            reloader: Reloader::new(args, config),
            _env: Box::new(env),
        }
    }

    fn edit(&self, change: impl FnOnce(&mut AppConfig)) {
        AppConfig::update(&self.dir, change).unwrap();
    }

    fn reload(&self) -> Result<(Vec<String>, Vec<String>), String> {
        let report = self.reloader.reload(&self.state)?;
        Ok((report.applied, report.restart_required))
    }

    fn write(&self, text: &str) {
        std::fs::write(self.dir.join("config.toml"), text).unwrap();
    }
}

impl Drop for Fixture {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.dir);
    }
}

fn local(id: &str, dir: &std::path::Path) -> Source {
    let mut source = Source::new_local(id, &dir.join("music").to_string_lossy());
    source.id = id.into();
    source
}

fn strings<const N: usize>(keys: [&str; N]) -> Vec<String> {
    keys.map(str::to_string).to_vec()
}

#[test]
fn an_unchanged_file_reports_nothing_896() {
    let f = Fixture::new(ServeArgs::default());
    assert_eq!(f.reload().unwrap(), (vec![], vec![]));
}

#[test]
fn live_keys_are_applied_and_the_others_named_896() {
    let f = Fixture::new(ServeArgs::default());
    f.edit(|c| {
        c.settings.playback.max_volume = 60;
        c.settings.system.device_name = "kitchen".into();
        c.update_channel = "stable".into();
        c.port = 4000;
        c.host = "127.0.0.1".into();
        c.audio_device = Some("Other DAC".into());
        c.audio_exclusive = false;
        c.data_dir = Some(f.dir.clone());
        c.mpd_port = 0;
        c.settings.hardware.lirc_socket = "/run/other".into();
    });
    let (applied, restart) = f.reload().unwrap();
    assert_eq!(
        applied,
        strings([
            // `mpd_port = 0` switches MPD off at once (#1087)
            "settings.network.mpd_server",
            "settings.playback.max_volume",
            "settings.system.device_name",
            "update_channel"
        ])
    );
    assert_eq!(
        restart,
        strings([
            "audio_device",
            "audio_exclusive",
            "data_dir",
            "host",
            "mpd_port",
            "port",
            "settings.hardware.lirc_socket"
        ])
    );
    {
        let settings = f.state.settings.read().unwrap();
        assert_eq!(settings.playback.max_volume, 60);
        assert_eq!(settings.system.device_name, "kitchen");
        // in memory too: the next change from the UI writes it back
        assert_eq!(settings.hardware.lirc_socket, "/run/other");
    }
    assert_eq!(f.state.updater.channel(), UpdateChannel::Stable);

    // what still waits for a restart is named again, the rest is done
    assert_eq!(f.reload().unwrap(), (vec![], restart));
}

#[test]
fn the_file_is_never_written_896() {
    let f = Fixture::new(ServeArgs::default());
    let text = "# my notes\nport = 3000\n[settings.spotify]\nenabled = true\nusername = \"u\"\n";
    f.write(text);
    let (applied, _) = f.reload().unwrap();
    // the legacy section is still read as a source (#737)
    assert!(
        applied.contains(&"sources.spotify".to_string()),
        "{applied:?}"
    );
    let after = std::fs::read_to_string(f.dir.join("config.toml")).unwrap();
    assert_eq!(after, text);
}

#[test]
fn sources_follow_the_file_896() {
    let f = Fixture::new(ServeArgs::default());
    let dir = f.dir.clone();
    f.edit(|c| {
        c.sources.remove(0);
        c.sources[0].name = "renamed".into();
        c.sources.push(local("new", &dir));
    });
    let (applied, restart) = f.reload().unwrap();
    assert_eq!(
        applied,
        strings(["sources.nas", "sources.new", "sources.usb"])
    );
    assert!(restart.is_empty());
    let list = f.state.sources.list();
    let ids: Vec<&str> = list.iter().map(|s| s.id.as_str()).collect();
    assert_eq!(ids, ["usb", "new"]);
    assert_eq!(list[0].name, "renamed");

    f.edit(|c| c.sources.reverse());
    assert_eq!(f.reload().unwrap().0, strings(["sources"]));
    assert_eq!(f.state.sources.list()[0].id, "new");
}

#[test]
fn a_bad_file_changes_nothing_and_says_why_896() {
    let f = Fixture::new(ServeArgs::default());
    let settings = f.state.settings.read().unwrap().clone();
    let sources = f.state.sources.list();
    let missing_folder = "[[sources]]\nid = \"x\"\nname = \"x\"\nkind = \"local\"\n\
         path = \"/no/such/folder/896\"\nenabled = true\n\
         [settings.playback]\nmax_volume = 10\n";
    for (text, why) in [
        ("port = 3000\nvolume = = 3\n", "ligne 2"),
        ("[settings.playback]\nmax_volume = 0\n", "max_volume"),
        ("host = \"not an address\"\n", "adresse"),
        ("", "vide"),
        (missing_folder, "sources"),
    ] {
        f.write(text);
        let error = f.reload().unwrap_err();
        assert!(error.contains(why), "{why}: {error}");
        assert_eq!(*f.state.settings.read().unwrap(), settings, "{why}");
        assert_eq!(f.state.sources.list(), sources, "{why}");
    }
    // the defaults would drop every source
    std::fs::remove_file(f.dir.join("config.toml")).unwrap();
    assert!(f.reload().unwrap_err().contains("introuvable"));
    assert_eq!(f.state.sources.list(), sources);
}

#[test]
fn the_error_of_a_bad_file_does_not_quote_it_896() {
    let f = Fixture::new(ServeArgs::default());
    f.write("[settings.lastfm]\nsession_key = \"hunter2\n");
    assert!(!f.reload().unwrap_err().contains("hunter2"));
}

#[test]
fn reload_leaves_the_player_alone_896() {
    let f = Fixture::new(ServeArgs::default());
    let engine = &f.state.engine;
    engine.enqueue(Track::new("src://nas/a.flac".into(), "nas".into()));
    engine.enqueue(Track::new("src://nas/b.flac".into(), "nas".into()));
    engine.set_volume(33);
    engine.set_muted(true);
    let player = || {
        let s = engine.state();
        let uris: Vec<String> = s.queue.iter().map(|t| t.uri.clone()).collect();
        (s.status, uris, s.queue_index, s.volume, s.muted)
    };
    let before = player();
    let dir = f.dir.clone();
    f.edit(|c| {
        c.volume = 10; // only read at startup
        c.settings.system.device_name = "kitchen".into();
        c.sources.push(local("new", &dir));
    });
    assert_eq!(f.reload().unwrap().1, strings(["volume"]));
    std::thread::sleep(Duration::from_millis(200)); // the engine applies its commands
    assert_eq!(player(), before);
}

#[test]
fn command_line_overrides_are_not_changes_896() {
    let f = Fixture::new(ServeArgs {
        port: Some(8123),
        device: Some("CLI DAC".into()),
        volume: Some(5),
        no_auto_update: true,
        ..Default::default()
    });
    assert_eq!(f.reload().unwrap(), (vec![], vec![]));
}

/// `run_serve` exports the data directory for the other crates once started:
/// that is not something the user changed.
#[test]
fn the_exported_data_dir_is_not_a_change_896() {
    let env = crate::config::TEST_ENV
        .write()
        .unwrap_or_else(|e| e.into_inner());
    let f = Fixture::with_env(ServeArgs::default(), env);
    unsafe { std::env::set_var("AURIS_DATA_DIR", &f.dir) };
    let report = f.reload();
    unsafe { std::env::remove_var("AURIS_DATA_DIR") };
    assert_eq!(report.unwrap(), (vec![], vec![]));
}

#[test]
fn what_the_api_changed_live_is_not_a_change_896() {
    let f = Fixture::new(ServeArgs::default());
    // what the sinks of app.rs do: the file and the running copy together
    let change = |c: &mut AppConfig| {
        c.audio_device = Some("Picked in the UI".into());
        c.audio_exclusive = false;
    };
    f.edit(change);
    f.reloader.note(change);
    assert_eq!(f.reload().unwrap(), (vec![], vec![]));
}

#[tokio::test]
async fn stop_answers_before_it_stops_896() {
    let stop = Arc::new(tokio::sync::Notify::new());
    let reloader = Reloader::new(ServeArgs::default(), AppConfig::default());
    let control = server_control(Arc::new(reloader), stop.clone());
    let reply = (control.stop)();
    assert_eq!(reply.pid, std::process::id());
    assert_eq!(reply.args[0], "serve");
    assert!(reply.args.contains(&"--data-dir".to_string()));
    let early = tokio::time::timeout(REPLY_DELAY / 4, stop.notified()).await;
    assert!(early.is_err(), "stopped before the reply");
    tokio::time::timeout(Duration::from_secs(5), stop.notified())
        .await
        .expect("never stopped");
}
