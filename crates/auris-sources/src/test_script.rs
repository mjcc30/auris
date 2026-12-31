//! Test helper: a fake program that a test writes, then runs (#938, #1070).

use std::path::Path;

/// Writes the executable script `body`. On Unix a child process writes it: a
/// program started meanwhile by another test would inherit the file open for
/// writing, and running the script then fails with "Text file busy".
pub(crate) fn write_script(path: &Path, body: &str) {
    #[cfg(windows)]
    std::fs::write(path, body).unwrap();
    #[cfg(unix)]
    {
        let written = std::process::Command::new("/bin/sh")
            .args(["-c", r#"printf '%s' "$2" > "$1" && chmod 755 "$1""#, "sh"])
            .arg(path)
            .arg(body)
            .status()
            .unwrap();
        assert!(written.success(), "{written}");
    }
}
