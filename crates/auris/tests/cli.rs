//! CLI binary test: `auris version`, `--help`, `audio-devices`.

use std::process::Command;

#[test]
fn version_affiche_nom_et_version() {
    let out = Command::new(env!("CARGO_BIN_EXE_auris"))
        .arg("version")
        .output()
        .unwrap();
    assert!(out.status.success());
    let s = String::from_utf8_lossy(&out.stdout);
    assert!(s.contains("auris"), "sortie: {s}");
    assert!(s.contains("0.9.1"), "sortie: {s}");
    // build stamp (#192): the embedded commit must be displayed
    assert!(s.contains(env!("AURIS_GIT_DESCRIBE")), "sortie: {s}");
}

#[test]
fn help_liste_les_commandes() {
    let out = Command::new(env!("CARGO_BIN_EXE_auris"))
        .arg("--help")
        .output()
        .unwrap();
    assert!(out.status.success());
    let s = String::from_utf8_lossy(&out.stdout);
    assert!(s.contains("serve"), "sortie: {s}");
    assert!(s.contains("update"), "sortie: {s}");
    assert!(s.contains("audio-devices"), "sortie: {s}");
}

#[test]
fn audio_devices_repond() {
    // without a DAC in CI the list may be empty, but the command must succeed
    let out = Command::new(env!("CARGO_BIN_EXE_auris"))
        .arg("audio-devices")
        .output()
        .unwrap();
    assert!(out.status.success());
}

#[test]
fn commande_inconnue_echoue() {
    let out = Command::new(env!("CARGO_BIN_EXE_auris"))
        .arg("nimportequoi")
        .output()
        .unwrap();
    assert!(!out.status.success());
}

/// HTTP server on 127.0.0.1 answering every request with `status` and `body`.
fn fake_server(status: &'static str, body: &'static str) -> u16 {
    use std::io::{Read, Write};
    let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let port = listener.local_addr().unwrap().port();
    std::thread::spawn(move || {
        for mut stream in listener.incoming().flatten() {
            let _ = stream.read(&mut [0u8; 2048]);
            let _ = write!(stream, "HTTP/1.0 {status}\r\n\r\n{body}");
        }
    });
    port
}

/// Port of 127.0.0.1 nobody listens on.
fn free_port() -> u16 {
    std::net::TcpListener::bind("127.0.0.1:0")
        .unwrap()
        .local_addr()
        .unwrap()
        .port()
}

/// Runs `auris <command> --port <port>` on an empty data dir.
fn control(command: &str, port: u16) -> (Option<i32>, String) {
    let dir = std::env::temp_dir().join(format!("auris-cli-896-{}-{port}", std::process::id()));
    let out = Command::new(env!("CARGO_BIN_EXE_auris"))
        .args([command, "--port", &port.to_string(), "--data-dir"])
        .arg(&dir)
        .env_remove("AURIS_TOKEN")
        .output()
        .unwrap();
    let text = String::from_utf8_lossy(&out.stdout) + String::from_utf8_lossy(&out.stderr);
    (out.status.code(), text.into_owned())
}

#[test]
fn status_exits_0_when_the_server_runs_896() {
    let port = fake_server(
        "200 OK",
        r#"{"name":"Auris","version":"9.9.9","git":"abc","uptime_secs":3725}"#,
    );
    let (code, text) = control("status", port);
    assert_eq!(code, Some(0), "{text}");
    assert!(text.contains("9.9.9"), "{text}");
    assert!(text.contains("1h 02m"), "{text}");
    assert!(text.contains(&port.to_string()), "{text}");
}

#[test]
fn status_exits_3_when_the_server_is_stopped_896() {
    let (code, text) = control("status", free_port());
    assert_eq!(code, Some(3), "{text}");
    // another program on the port is not Auris
    let (code, text) = control("status", fake_server("200 OK", r#"{"name":"other"}"#));
    assert_eq!(code, Some(3), "{text}");
}

#[test]
fn stop_and_reload_without_a_server_896() {
    let (code, text) = control("stop", free_port());
    assert_eq!(code, Some(0), "already stopped is a success: {text}");
    let (code, text) = control("reload", free_port());
    assert_eq!(code, Some(3), "{text}");
}

#[test]
fn start_does_nothing_when_the_server_runs_896() {
    let port = fake_server("200 OK", r#"{"name":"Auris","version":"9.9.9"}"#);
    let (code, text) = control("start", port);
    assert_eq!(code, Some(0), "{text}");
    assert!(text.contains("already running"), "{text}");
}

/// Data directory removed at the end of the test.
struct Dir(std::path::PathBuf);

impl Dir {
    fn new(tag: &str) -> Self {
        let name = format!("auris-cli-896-{tag}-{}", std::process::id());
        let dir = std::env::temp_dir().join(name);
        std::fs::create_dir_all(&dir).unwrap();
        Dir(dir)
    }

    /// `auris <args> --data-dir <this>`, without the variables of the user.
    fn auris(&self, args: &[&str]) -> (Option<i32>, String) {
        let mut command = Command::new(env!("CARGO_BIN_EXE_auris"));
        for name in ["AURIS_PORT", "AURIS_HOST", "AURIS_TOKEN", "AURIS_DATA_DIR"] {
            command.env_remove(name);
        }
        let out = command
            .args(args)
            .arg("--data-dir")
            .arg(&self.0)
            .output()
            .unwrap();
        let text = String::from_utf8_lossy(&out.stdout) + String::from_utf8_lossy(&out.stderr);
        (out.status.code(), text.into_owned())
    }
}

impl Drop for Dir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

#[test]
fn a_startup_error_is_in_the_log_file_896() {
    let dir = Dir::new("log");
    // no socket is opened: the address is refused before
    let port = free_port().to_string();
    let serve = ["serve", "--no-open", "--no-auto-update", "--port", &port];
    let (code, text) = dir.auris(&[&serve[..], &["--host", "not-an-address"]].concat());
    assert_eq!(code, Some(1), "{text}");
    let log = std::fs::read_to_string(dir.0.join("logs/auris.log")).unwrap();
    assert!(log.contains("ERROR"), "{log}");
    assert!(log.contains("adresse d'écoute invalide"), "{log}");
}

#[test]
fn a_port_taken_by_another_auris_is_in_the_log_file_896() {
    let dir = Dir::new("taken");
    let port = fake_server("200 OK", r#"{"name":"Auris"}"#).to_string();
    let (code, text) = dir.auris(&["serve", "--no-open", "--port", &port]);
    assert_eq!(code, Some(0), "{text}");
    let log = std::fs::read_to_string(dir.0.join("logs/auris.log")).unwrap();
    assert!(log.contains(&port), "{log}");
}

/// Fake Auris with an access token: 401 everywhere but on the public route.
fn protected_server() -> u16 {
    use std::io::{Read, Write};
    let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let port = listener.local_addr().unwrap().port();
    std::thread::spawn(move || {
        for mut stream in listener.incoming().flatten() {
            let mut buf = [0u8; 2048];
            let n = stream.read(&mut buf).unwrap_or(0);
            let reply = if buf[..n].starts_with(b"GET /api/auth/status") {
                "200 OK\r\n\r\n{\"required\":true,\"authenticated\":false}"
            } else {
                "401 Unauthorized\r\n\r\n{\"error\":\"auth required\"}"
            };
            let _ = write!(stream, "HTTP/1.0 {reply}");
        }
    });
    port
}

#[test]
fn serve_does_not_start_next_to_an_auris_with_a_token_931() {
    let dir = Dir::new("token-931");
    // no socket besides the web one, should the server start anyway
    let config = "mpd_port = 0\nauto_update = false\n[settings.system]\naccess_token = \"t\"\n\
                  [settings.network]\ndlna_renderer = false\n[settings.cast]\nenabled = false\n";
    std::fs::write(dir.0.join("config.toml"), config).unwrap();
    let port = protected_server().to_string();
    let serve = ["serve", "--no-open", "--host", "127.0.0.1", "--port", &port];
    let (code, text) = dir.auris(&serve);
    assert_eq!(code, Some(0), "{text}");
    assert!(text.contains("déjà en cours"), "{text}");
}

/// Fake server that counts the stop requests it gets.
fn stoppable_server() -> (u16, std::sync::Arc<std::sync::atomic::AtomicUsize>) {
    use std::io::{Read, Write};
    use std::sync::atomic::{AtomicUsize, Ordering};
    let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let port = listener.local_addr().unwrap().port();
    let stops = std::sync::Arc::new(AtomicUsize::new(0));
    let count = stops.clone();
    std::thread::spawn(move || {
        for mut stream in listener.incoming().flatten() {
            let mut buf = [0u8; 2048];
            let n = stream.read(&mut buf).unwrap_or(0);
            let body = if buf[..n].starts_with(b"POST /api/server/stop") {
                count.fetch_add(1, Ordering::SeqCst);
                r#"{"error":"stop refused"}"#
            } else {
                r#"{"name":"Auris","version":"9.9.9"}"#
            };
            let status = if body.contains("error") { 500 } else { 200 };
            let _ = write!(stream, "HTTP/1.0 {status} x\r\n\r\n{body}");
        }
    });
    (port, stops)
}

#[test]
fn a_data_dir_without_a_server_stops_no_other_one_896() {
    use std::sync::atomic::Ordering;
    let dir = Dir::new("other");
    let (port, stops) = stoppable_server();
    // the port of this directory is used by the server of another one
    std::fs::write(dir.0.join("config.toml"), format!("port = {port}\n")).unwrap();
    let (code, text) = dir.auris(&["stop"]);
    assert_eq!(code, Some(0), "{text}");
    assert!(text.contains("no server recorded in"), "{text}");
    let (code, text) = dir.auris(&["reload"]);
    assert_eq!(code, Some(3), "{text}");
    assert!(text.contains("no server recorded in"), "{text}");
    assert_eq!(dir.auris(&["status"]).0, Some(3));

    // left behind by a server that was killed (no process has this id)
    let stale = format!("127.0.0.1:{port} {}", u32::MAX);
    std::fs::write(dir.0.join("server.addr"), stale).unwrap();
    let (code, text) = dir.auris(&["stop"]);
    assert_eq!(code, Some(0), "{text}");
    assert_eq!(stops.load(Ordering::SeqCst), 0);
}

#[test]
fn restart_checks_config_toml_before_it_stops_the_server_896() {
    use std::sync::atomic::Ordering;
    let dir = Dir::new("check");
    let (port, stops) = stoppable_server();
    let recorded = format!("127.0.0.1:{port} {}", std::process::id());
    std::fs::write(dir.0.join("server.addr"), recorded).unwrap();
    let config = |text: &str| std::fs::write(dir.0.join("config.toml"), text).unwrap();
    for (text, why) in [
        ("port = 3000\nvolume = = 1\n", "ligne 2"),
        ("host = \"not-an-address\"\n", "adresse d'écoute invalide"),
    ] {
        config(text);
        let (code, text) = dir.auris(&["restart"]);
        assert_eq!(code, Some(1), "{text}");
        assert!(text.contains(why), "{text}");
        assert!(text.contains("still runs"), "{text}");
        assert_eq!(stops.load(Ordering::SeqCst), 0);
    }
    // a valid file lets the stop go
    config("port = 3000\n");
    let (code, text) = dir.auris(&["restart"]);
    assert_eq!(code, Some(1), "{text}");
    assert!(text.contains("stop refused"), "{text}");
    assert_eq!(stops.load(Ordering::SeqCst), 1);
}

/// The whole life of a server started by hand. Linux only: a real server
/// opens a multicast socket, for which the Windows firewall asks the user.
#[cfg(target_os = "linux")]
#[test]
fn a_server_started_by_hand_is_managed_until_it_stops_896() {
    /// Kills what a failed test would leave behind.
    struct Server {
        dir: std::path::PathBuf,
        pid: String,
    }
    impl Server {
        fn auris(&mut self, args: &[&str]) -> (Option<i32>, String) {
            let mut command = Command::new(env!("CARGO_BIN_EXE_auris"));
            for name in ["AURIS_PORT", "AURIS_HOST", "AURIS_TOKEN"] {
                command.env_remove(name);
            }
            let out = command
                .args(args)
                .arg("--data-dir")
                .arg(&self.dir)
                .output()
                .unwrap();
            let text = String::from_utf8_lossy(&out.stdout) + String::from_utf8_lossy(&out.stderr);
            if let Some((_, rest)) = text.split_once("(pid ") {
                self.pid = rest.split(')').next().unwrap().to_string();
            }
            (out.status.code(), text.into_owned())
        }
        fn configure(&self, port: u16, max_volume: u8) {
            let config = format!(
                "port = {port}\nhost = \"127.0.0.1\"\nmpd_port = 0\nauto_update = false\n\
                 [settings.playback]\nmax_volume = {max_volume}\n\
                 [settings.network]\ndlna_renderer = false\n[settings.cast]\nenabled = false\n"
            );
            std::fs::write(self.dir.join("config.toml"), config).unwrap();
        }
        fn exists(&self) -> bool {
            std::path::Path::new(&format!("/proc/{}", self.pid)).exists()
        }
    }
    impl Drop for Server {
        fn drop(&mut self) {
            if !self.pid.is_empty() && self.exists() {
                let _ = Command::new("kill").args(["-9", &self.pid]).status();
            }
            let _ = std::fs::remove_dir_all(&self.dir);
        }
    }

    let dir = std::env::temp_dir().join(format!("auris-life-896-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let mut server = Server {
        dir,
        pid: String::new(),
    };
    let (first, second) = (free_port(), free_port());
    server.configure(first, 90);

    let (code, text) = server.auris(&["start"]);
    assert_eq!(code, Some(0), "{text}");
    assert!(text.contains(&format!("127.0.0.1:{first}")), "{text}");
    let started = server.pid.clone();
    assert!(server.exists(), "{text}");

    server.configure(second, 60);
    let (code, text) = server.auris(&["reload"]);
    assert_eq!(code, Some(0), "{text}");
    let (applied, restart) = text.split_once("restart required").expect(&text);
    assert!(applied.contains("settings.playback.max_volume"), "{text}");
    assert!(restart.contains("\n  port\n"), "{text}");

    let (code, text) = server.auris(&["restart"]);
    assert_eq!(code, Some(0), "{text}");
    assert_ne!(server.pid, started, "{text}");
    let (code, text) = server.auris(&["status"]);
    assert_eq!(code, Some(0), "{text}");
    assert!(text.contains(&format!("127.0.0.1:{second}")), "{text}");

    let (code, text) = server.auris(&["logs", "-n", "1"]);
    assert_eq!((code, text.lines().count()), (Some(0), 1), "{text}");

    let (code, text) = server.auris(&["stop"]);
    assert_eq!(code, Some(0), "{text}");
    assert!(!server.exists(), "still there after stop: {text}");
    assert_eq!(server.auris(&["status"]).0, Some(3));
}
