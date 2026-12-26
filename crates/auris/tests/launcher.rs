//! `auris-launcher` and `auris start --open` (#1092). No failing launcher here: it would
//! wait on a message box.

use std::io::{Read, Write};
use std::net::TcpListener;
use std::process::{Command, Output};

/// Port of a server on 127.0.0.1 that gives the same reply to every request.
fn server(body: &'static str) -> u16 {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let port = listener.local_addr().unwrap().port();
    std::thread::spawn(move || {
        for mut stream in listener.incoming().flatten() {
            let _ = stream.read(&mut [0u8; 2048]);
            let _ = write!(stream, "HTTP/1.0 200 OK\r\n\r\n{body}");
        }
    });
    port
}

fn run(exe: &str, args: &[&str]) -> Output {
    let mut command = Command::new(exe);
    for name in ["AURIS_PORT", "AURIS_HOST", "AURIS_TOKEN", "AURIS_DATA_DIR"] {
        command.env_remove(name);
    }
    command.args(args).output().unwrap()
}

#[test]
fn the_launcher_hands_its_command_to_auris_and_says_nothing_1092() {
    let port = server(r#"{"name":"Auris"}"#).to_string();
    let out = run(
        env!("CARGO_BIN_EXE_auris-launcher"),
        &["start", "--port", &port],
    );
    assert!(out.status.success());
    assert!(out.stdout.is_empty() && out.stderr.is_empty());
}

#[test]
fn start_names_a_port_used_by_another_program_1092() {
    let port = server("<title>Other</title>").to_string();
    let dir = std::env::temp_dir().join(format!("auris-taken-1092-{}", std::process::id()));
    let data_dir = dir.to_string_lossy();
    let out = run(
        env!("CARGO_BIN_EXE_auris"),
        &["start", "--port", &port, "--data-dir", &data_dir],
    );
    let text = String::from_utf8_lossy(&out.stderr);
    assert_eq!(out.status.code(), Some(1), "{text}");
    let why = format!("port {port} is used by another program");
    assert!(text.contains(&why), "{text}");
    assert!(!dir.exists(), "a server was started");
}

/// Only the launcher is a window program: `auris version` must still write in a terminal.
#[cfg(windows)]
#[test]
fn only_the_launcher_has_no_console_1092() {
    let subsystem = |exe: &str| {
        let bytes = std::fs::read(exe).unwrap();
        let at = |i: usize| usize::from(u16::from_le_bytes([bytes[i], bytes[i + 1]]));
        // e_lfanew, then Subsystem in the optional header
        at(at(0x3c) + 24 + 68)
    };
    assert_eq!(subsystem(env!("CARGO_BIN_EXE_auris-launcher")), 2); // GUI
    assert_eq!(subsystem(env!("CARGO_BIN_EXE_auris")), 3); // console
}
