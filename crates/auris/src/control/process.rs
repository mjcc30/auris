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

/// `true` when `argv` runs and writes something on its standard output.
pub(super) fn prints(argv: &[String]) -> bool {
    Command::new(&argv[0])
        .args(&argv[1..])
        .output()
        .is_ok_and(|o| !o.stdout.is_empty())
}

/// Starts this binary with `argv`, away from the terminal: closing it, or
/// Ctrl-C in it, leaves the server running.
pub(super) fn spawn_detached(argv: &[String]) -> Result<Child> {
    let exe = std::env::current_exe().context("cannot find the auris binary")?;
    detached(Command::new(exe).args(argv))
        .spawn()
        .context("cannot start the server")
}

/// Opens `url` in the browser of the user.
pub(super) fn open_page(url: &str) -> Result<()> {
    let (program, args) = crate::launch::browser_cmd(url);
    detached(Command::new(program).args(args))
        .spawn()
        .context("cannot open the browser")?;
    Ok(())
}

/// `command` without the terminal, nor the pipes, of this process.
fn detached(command: &mut Command) -> &mut Command {
    command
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
        // not DETACHED_PROCESS: with no console at all, each ffmpeg the server
        // runs would open a window
        const CREATE_NO_WINDOW: u32 = 0x0800_0000;
        const CREATE_NEW_PROCESS_GROUP: u32 = 0x200;
        command.creation_flags(CREATE_NO_WINDOW | CREATE_NEW_PROCESS_GROUP);
        keep_std_handles();
    }
    command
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

    /// Run by the next test in a process started like the server.
    #[cfg(windows)]
    #[test]
    #[ignore = "helper"]
    fn helper_has_a_console_896() {
        unsafe extern "system" {
            fn GetConsoleCP() -> u32;
        }
        // SAFETY: no argument, returns 0 without a console.
        assert_ne!(unsafe { GetConsoleCP() }, 0);
    }

    /// Without one, Windows opens a window for each ffmpeg the server runs.
    #[cfg(windows)]
    #[test]
    fn a_detached_server_keeps_a_hidden_console_896() {
        let helper = "control::process::tests::helper_has_a_console_896";
        let argv = ["--exact", helper, "--ignored"].map(str::to_string);
        assert!(spawn_detached(&argv).unwrap().wait().unwrap().success());
    }

    #[test]
    fn run_returns_the_exit_code_896() {
        let exe = std::env::current_exe().unwrap();
        let argv = |arg: &str| vec![exe.to_string_lossy().into_owned(), arg.to_string()];
        assert_eq!(run(&argv("--list")).unwrap(), 0);
        assert_ne!(run(&argv("--no-such-option")).unwrap(), 0);
        assert!(run(&["no-such-program-896".to_string()]).is_err());
    }

    #[test]
    fn prints_only_counts_standard_output_941() {
        let exe = std::env::current_exe().unwrap();
        let argv = |arg: &str| vec![exe.to_string_lossy().into_owned(), arg.to_string()];
        assert!(prints(&argv("--list")));
        // says why on stderr, like journalctl without a journal
        assert!(!prints(&argv("--no-such-option")));
        assert!(!prints(&["no-such-program-941".to_string()]));
    }
}
