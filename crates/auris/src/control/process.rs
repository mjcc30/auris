//! Processes started or watched by the control commands.

use std::process::{Child, Command, Stdio};

use anyhow::{Context, Result};

/// Runs `argv` in the terminal of the user (systemctl may ask for a password)
/// and returns its exit code.
pub(super) fn run(argv: &[String]) -> Result<i32> {
    let status = Command::new(&argv[0])
        .args(&argv[1..])
        .status()
        .with_context(|| format!("cannot run {}", argv[0]))?;
    Ok(status.code().unwrap_or(1))
}

/// Starts this binary with `argv`, away from the terminal: closing it, or
/// Ctrl-C in it, leaves the server running.
pub(super) fn spawn_detached(argv: &[String]) -> Result<Child> {
    let exe = std::env::current_exe().context("cannot find the auris binary")?;
    let mut command = Command::new(exe);
    command
        .args(argv)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null());
    #[cfg(unix)]
    {
        use std::os::unix::process::CommandExt;
        command.process_group(0);
    }
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        const DETACHED_PROCESS: u32 = 0x8;
        const CREATE_NEW_PROCESS_GROUP: u32 = 0x200;
        command.creation_flags(DETACHED_PROCESS | CREATE_NEW_PROCESS_GROUP);
        keep_std_handles();
    }
    command.spawn().context("cannot start the server")
}

/// Windows children inherit every inheritable handle: with `auris start | more`
/// the server would hold the pipe, and the reader would wait for it forever.
#[cfg(windows)]
fn keep_std_handles() {
    use std::os::windows::io::{AsRawHandle, RawHandle};
    const HANDLE_FLAG_INHERIT: u32 = 1;
    unsafe extern "system" {
        fn SetHandleInformation(handle: RawHandle, mask: u32, flags: u32) -> i32;
    }
    for handle in [
        std::io::stdin().as_raw_handle(),
        std::io::stdout().as_raw_handle(),
        std::io::stderr().as_raw_handle(),
    ] {
        // SAFETY: only clears a flag of a handle this process owns; a missing
        // one (null) is refused by the call, which is harmless here.
        unsafe { SetHandleInformation(handle, HANDLE_FLAG_INHERIT, 0) };
    }
}

/// `true` while a process with this id exists.
pub(super) fn is_alive(pid: u32) -> bool {
    if cfg!(target_os = "linux") {
        return std::path::Path::new(&format!("/proc/{pid}")).exists();
    }
    let pid = pid.to_string();
    let output = if cfg!(windows) {
        let filter = format!("PID eq {pid}");
        Command::new("tasklist")
            .args(["/NH", "/FO", "CSV", "/FI", &filter])
            .output()
    } else {
        Command::new("ps").args(["-o", "pid=", "-p", &pid]).output()
    };
    output.is_ok_and(|o| {
        String::from_utf8_lossy(&o.stdout)
            .split(|c: char| !c.is_ascii_digit())
            .any(|word| word == pid)
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn is_alive_follows_the_process_896() {
        assert!(is_alive(std::process::id()));
        let exe = std::env::current_exe().unwrap();
        let mut child = Command::new(exe)
            .arg("--list")
            .stdout(Stdio::null())
            .spawn()
            .unwrap();
        let pid = child.id();
        child.wait().unwrap();
        drop(child);
        assert!(!is_alive(pid));
    }

    #[test]
    fn run_returns_the_exit_code_896() {
        let exe = std::env::current_exe().unwrap();
        let argv = |arg: &str| vec![exe.to_string_lossy().into_owned(), arg.to_string()];
        assert_eq!(run(&argv("--list")).unwrap(), 0);
        assert_ne!(run(&argv("--no-such-option")).unwrap(), 0);
        assert!(run(&["no-such-program-896".to_string()]).is_err());
    }
}
