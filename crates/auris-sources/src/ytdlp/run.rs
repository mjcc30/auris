//! Runs yt-dlp for a limited time (#1170). `Command::output` waits for ever for
//! one that hangs, and for any child of it that keeps its output open.

use std::io::{Error, ErrorKind, Read, Result};
use std::process::{Child, Command, Output, Stdio};
use std::sync::mpsc;
use std::time::{Duration, Instant};

/// Runs the yt-dlp `cmd`, for `limit` at most.
pub(crate) fn spawn_ytdlp(cmd: &str, args: &[&str], limit: Duration) -> Result<Output> {
    let mut command = Command::new(cmd);
    // UTF-8 whatever the console code page: Windows gets cp1252 otherwise,
    // which turns every accented title into U+FFFD
    command.args(["--encoding", "utf-8"]).args(args);
    output_within(&mut command, limit)
}

/// `command.output()`, over after `limit`: the program is then killed with
/// everything it started, and the error is `TimedOut`.
pub(super) fn output_within(command: &mut Command, limit: Duration) -> Result<Output> {
    let deadline = Instant::now() + limit;
    command
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    #[cfg(unix)]
    std::os::unix::process::CommandExt::process_group(command, 0);
    let mut child = command.spawn()?;
    let family = Family::of(&child);
    // read while waiting: a program whose output is not read stops
    let stdout = read_aside(child.stdout.take());
    let stderr = read_aside(child.stderr.take());

    let left = || deadline.saturating_duration_since(Instant::now());
    if let Ok(stdout) = stdout.recv_timeout(left())
        && let Ok(stderr) = stderr.recv_timeout(left())
    {
        let (stdout, stderr) = (stdout?, stderr?);
        // both are closed: it is over, or about to be
        loop {
            if let Some(status) = child.try_wait()? {
                return Ok(Output {
                    status,
                    stdout,
                    stderr,
                });
            }
            if left().is_zero() {
                break;
            }
            std::thread::sleep(Duration::from_millis(5));
        }
    }
    family.kill();
    let _ = child.kill();
    // aside: a program stuck in a disk access only dies once it gets out of it
    std::thread::spawn(move || child.wait());
    let after = format!("arrêté après {} s", limit.as_secs());
    Err(Error::new(ErrorKind::TimedOut, after))
}

/// All that `pipe` gives, read by a thread of its own.
fn read_aside(pipe: Option<impl Read + Send + 'static>) -> mpsc::Receiver<Result<Vec<u8>>> {
    let (tx, rx) = mpsc::channel();
    std::thread::spawn(move || {
        let mut all = Vec::new();
        let read = pipe.map_or(Ok(0), |mut pipe| pipe.read_to_end(&mut all));
        let _ = tx.send(read.map(|_| all));
    });
    rx
}

/// A program and everything it starts: on Unix, the process group it leads.
#[cfg(unix)]
struct Family(u32);

#[cfg(unix)]
impl Family {
    fn of(child: &Child) -> Self {
        Family(child.id())
    }

    /// To be called before the program is waited for: until then its number,
    /// which is the one of the group, is not given to another program.
    fn kill(&self) {
        // SAFETY: a plain system call, on a group made of this program only
        unsafe { libc::kill(-(self.0 as libc::pid_t), libc::SIGKILL) };
    }
}

/// A program and everything it starts: on Windows, a job, which also holds the
/// children whose parent is gone.
#[cfg(windows)]
struct Family(Option<std::os::windows::io::OwnedHandle>);

#[cfg(windows)]
impl Family {
    fn of(child: &Child) -> Self {
        use std::os::windows::io::{AsRawHandle, FromRawHandle, OwnedHandle};
        use windows::Win32::Foundation::HANDLE;
        use windows::Win32::System::JobObjects::{AssignProcessToJobObject, CreateJobObjectW};

        // SAFETY: the job is ours alone, and `child` keeps its handle open
        Family(unsafe {
            CreateJobObjectW(None, None).ok().and_then(|job| {
                let owned = OwnedHandle::from_raw_handle(job.0);
                AssignProcessToJobObject(job, HANDLE(child.as_raw_handle())).ok()?;
                Some(owned)
            })
        })
    }

    fn kill(&self) {
        use std::os::windows::io::AsRawHandle;
        use windows::Win32::Foundation::HANDLE;
        use windows::Win32::System::JobObjects::TerminateJobObject;

        if let Some(job) = &self.0 {
            // SAFETY: the handle is open as long as `job`
            let _ = unsafe { TerminateJobObject(HANDLE(job.as_raw_handle()), 1) };
        }
    }
}

#[cfg(test)]
mod tests {
    use std::path::{Path, PathBuf};

    use super::*;
    use crate::test_script::write_script;

    /// A folder with the script `tool.cmd`, removed at the end.
    struct Tool(PathBuf);

    impl Tool {
        fn new(windows: &str, unix: &str) -> Self {
            let dir = std::env::temp_dir().join(format!("auris-run-{}", uuid::Uuid::new_v4()));
            std::fs::create_dir_all(&dir).unwrap();
            let body = if cfg!(windows) {
                format!("@echo off\r\n{}\r\n", windows.replace('\n', "\r\n"))
            } else {
                format!("#!/bin/sh\n{unix}\n")
            };
            write_script(&dir.join("tool.cmd"), &body);
            Tool(dir)
        }

        fn run(&self, limit: Duration) -> Result<Output> {
            let mut command = Command::new(self.0.join("tool.cmd"));
            output_within(command.current_dir(&self.0), limit)
        }
    }

    impl Drop for Tool {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    /// The child of both tools below: alive for 20 s, it adds a line to
    /// `beats` every second.
    const CHILD_WINDOWS: &str =
        "for /l %%i in (1,1,20) do (echo x>>beats& ping -n 2 127.0.0.1 >nul)";
    const CHILD_UNIX: &str = "for i in $(seq 20); do echo x >> beats; sleep 1; done";

    fn beats(dir: &Path) -> usize {
        std::fs::read(dir.join("beats")).map_or(0, |b| b.len())
    }

    /// The tool is stopped after 3 s, and so is the child it started.
    fn stopped_with_its_child(tool: Tool) {
        let start = Instant::now();
        let error = tool.run(Duration::from_secs(3)).unwrap_err();
        let waited = start.elapsed();
        assert_eq!(error.kind(), ErrorKind::TimedOut);
        assert!(waited < Duration::from_secs(6), "stopped after {waited:?}");
        std::thread::sleep(Duration::from_millis(200));
        let before = beats(&tool.0);
        assert!(before > 0, "the child never started");
        std::thread::sleep(Duration::from_millis(2500));
        assert_eq!(beats(&tool.0), before, "the child goes on");
    }

    #[test]
    fn a_tool_that_hangs_is_stopped_with_its_child_1170() {
        stopped_with_its_child(Tool::new(
            &format!("start /b cmd /c \"{CHILD_WINDOWS}\"\nping -n 20 127.0.0.1 >nul"),
            &format!("({CHILD_UNIX}) &\nsleep 20"),
        ));
    }

    /// The tool itself is over at once: only its child keeps the pipe open.
    #[test]
    fn a_child_that_outlives_its_tool_is_stopped_1170() {
        stopped_with_its_child(Tool::new(
            &format!("start /b cmd /c \"{CHILD_WINDOWS}\"\necho done"),
            &format!("({CHILD_UNIX}) &\necho done"),
        ));
    }

    /// More than a pipe holds, on both outputs: it is read, not waited for.
    #[test]
    fn a_long_answer_is_read_whole_1170() {
        let tool = Tool::new(
            "for /l %%i in (1,1,3000) do (echo 0123456789012345678901234567890123456789& echo 0123456789012345678901234567890123456789 1>&2)\nexit /b 3",
            "for i in $(seq 3000); do echo 0123456789012345678901234567890123456789; echo 0123456789012345678901234567890123456789 >&2; done\nexit 3",
        );
        let out = tool.run(Duration::from_secs(60)).unwrap();
        assert_eq!(out.status.code(), Some(3));
        let lines = |out: &[u8]| String::from_utf8_lossy(out).lines().count();
        assert_eq!((lines(&out.stdout), lines(&out.stderr)), (3000, 3000));
    }

    #[test]
    fn a_missing_tool_is_still_not_found_1170() {
        let missing = output_within(&mut Command::new("/no/such/tool"), Duration::from_secs(1));
        assert_eq!(missing.unwrap_err().kind(), ErrorKind::NotFound);
    }
}
