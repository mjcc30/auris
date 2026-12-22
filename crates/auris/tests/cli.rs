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
    assert!(s.contains("0.9.0"), "sortie: {s}");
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
