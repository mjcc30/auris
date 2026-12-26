//! `auris-launcher [command]` (#1092): runs `auris` without a console window, for the
//! shortcuts and the start at login of Windows. Alone, it starts Auris and opens its page.
//! Silent when the command works; a message says why when it does not.
#![cfg_attr(windows, windows_subsystem = "windows")]

use std::ffi::OsString;
use std::path::Path;
use std::process::{Command, ExitCode};

fn main() -> ExitCode {
    let args = command(std::env::args_os().skip(1).collect());
    let exe = std::env::current_exe().unwrap_or_default();
    let exe = exe.with_file_name(format!("auris{}", std::env::consts::EXE_SUFFIX));
    match system::in_turn(|| run(&exe, &args)) {
        Ok(()) => ExitCode::SUCCESS,
        Err(why) => {
            system::show(&message(&args, &why, system::speaks_french()));
            ExitCode::FAILURE
        }
    }
}

fn command(args: Vec<OsString>) -> Vec<OsString> {
    if args.is_empty() {
        return vec!["start".into(), "--open".into()];
    }
    args
}

fn run(exe: &Path, args: &[OsString]) -> Result<(), String> {
    let mut command = Command::new(exe);
    #[cfg(windows)]
    std::os::windows::process::CommandExt::creation_flags(&mut command, 0x0800_0000); // CREATE_NO_WINDOW
    let out = command
        .args(args)
        .output()
        .map_err(|e| format!("{}: {e}", exe.display()))?;
    if out.status.success() {
        return Ok(());
    }
    Err(String::from_utf8_lossy(&out.stderr).trim().to_string())
}

fn message(args: &[OsString], why: &str, french: bool) -> String {
    let stop = args.first().is_some_and(|a| a == "stop");
    let (what, then, details) = match (french, stop) {
        (true, true) => (
            "Auris n'a pas pu s'arrêter.",
            "Redémarrez l'ordinateur pour l'arrêter.",
            "Détails :",
        ),
        (true, false) => (
            "Auris n'a pas pu démarrer.",
            "Un autre programme l'en empêche peut-être : fermez vos autres programmes ou \
             redémarrez l'ordinateur, puis réessayez.",
            "Détails :",
        ),
        (false, true) => (
            "Auris could not stop.",
            "Restart the computer to stop it.",
            "Details:",
        ),
        (false, false) => (
            "Auris could not start.",
            "Another program may be in the way: close your other programs or restart the \
             computer, then try again.",
            "Details:",
        ),
    };
    format!("{what}\n\n{then}\n\n{details} {why}")
}

#[cfg(windows)]
mod system {
    use std::ffi::c_void;
    use std::ptr::null;

    #[link(name = "user32")]
    unsafe extern "system" {
        fn MessageBoxW(owner: *const c_void, text: *const u16, title: *const u16, kind: u32)
        -> i32;
    }
    unsafe extern "system" {
        fn GetUserDefaultUILanguage() -> u16;
        fn CreateMutexW(security: *const c_void, owned: i32, name: *const u16) -> *mut c_void;
        fn WaitForSingleObject(handle: *mut c_void, millis: u32) -> u32;
        fn ReleaseMutex(handle: *mut c_void) -> i32;
    }

    fn wide(text: &str) -> Vec<u16> {
        text.encode_utf16().chain([0]).collect()
    }

    /// One launcher at a time: a double-click during the start at login waits for that
    /// server instead of starting a second one. Longer than `auris start` may take.
    pub fn in_turn<T>(job: impl FnOnce() -> T) -> T {
        let name = wide("Local\\AurisLauncher");
        // SAFETY: `name` ends with a zero; a null handle makes the other calls fail, and
        // Windows closes the handle at the end of the process.
        let mutex = unsafe {
            let mutex = CreateMutexW(null(), 0, name.as_ptr());
            WaitForSingleObject(mutex, 90_000);
            mutex
        };
        let result = job();
        // SAFETY: as above. Released before a message waits for the user.
        unsafe { ReleaseMutex(mutex) };
        result
    }

    pub fn show(text: &str) {
        const ICON_ERROR: u32 = 0x10;
        const SET_FOREGROUND: u32 = 0x1_0000;
        let (text, title) = (wide(text), wide("Auris"));
        let kind = ICON_ERROR | SET_FOREGROUND;
        // SAFETY: both texts end with a zero and outlive the call; no owner window.
        unsafe { MessageBoxW(null(), text.as_ptr(), title.as_ptr(), kind) };
    }

    pub fn speaks_french() -> bool {
        const PRIMARY_LANGUAGE: u16 = 0x3ff;
        const FRENCH: u16 = 0x0c;
        // SAFETY: no argument.
        unsafe { GetUserDefaultUILanguage() & PRIMARY_LANGUAGE == FRENCH }
    }
}

/// Nothing installs the launcher there: it only has to compile and pass its tests.
#[cfg(not(windows))]
mod system {
    pub fn in_turn<T>(job: impl FnOnce() -> T) -> T {
        job()
    }

    pub fn show(text: &str) {
        eprintln!("{text}");
    }

    pub fn speaks_french() -> bool {
        false
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn args(line: &str) -> Vec<OsString> {
        line.split_whitespace().map(OsString::from).collect()
    }

    #[test]
    fn alone_it_starts_auris_and_opens_the_page_1092() {
        assert_eq!(command(vec![]), args("start --open"));
        assert_eq!(command(args("stop")), args("stop"));
    }

    #[test]
    fn a_missing_program_is_named_1092() {
        let why = run(Path::new("no-such-auris-1092"), &args("start")).unwrap_err();
        assert!(why.contains("no-such-auris-1092"), "{why}");
    }

    #[test]
    fn a_failed_command_says_why_1092() {
        // the test program itself, with an option it does not know
        let exe = std::env::current_exe().unwrap();
        let why = run(&exe, &args("--no-such-option")).unwrap_err();
        assert!(why.contains("no-such-option"), "{why}");
        assert_eq!(run(&exe, &args("--list")), Ok(()));
    }

    #[test]
    fn the_message_follows_the_command_and_the_language_1092() {
        for (line, french, what) in [
            ("start --open", false, "Auris could not start."),
            ("stop", false, "Auris could not stop."),
            ("start", true, "Auris n'a pas pu démarrer."),
            ("stop", true, "Auris n'a pas pu s'arrêter."),
        ] {
            let text = message(&args(line), "port 3000 is used", french);
            assert!(text.starts_with(what), "{text}");
            assert!(text.ends_with(": port 3000 is used"), "{text}");
        }
    }
}
