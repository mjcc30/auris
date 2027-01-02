//! Writing the fake `bluetoothctl` to disk so that it can be run at once.

use std::path::Path;

/// Writes `script` to `bin` as an executable mock. The content goes to a
/// unique temporary name, is fsynced and closed BEFORE being renamed into
/// place, and the rename is followed by an exec probe with retries: on
/// overlayfs (ubuntu CI runner) a just-renamed file can still report
/// ETXTBSY ("Text file busy", os error 26) under parallel test load
/// (#542/#549 CI flakes).
pub(super) fn write_executable_mock(bin: &Path, script: &str) {
    use std::io::Write as _;
    use std::sync::atomic::{AtomicUsize, Ordering};
    static SEQ: AtomicUsize = AtomicUsize::new(0);
    let tmp = bin.with_extension(format!(
        "tmp-{}-{}",
        std::process::id(),
        SEQ.fetch_add(1, Ordering::Relaxed)
    ));
    // write + fsync + close BEFORE the rename, and chmod the temp file
    {
        let mut f = std::fs::File::create(&tmp).unwrap();
        f.write_all(script.as_bytes()).unwrap();
        f.sync_all().unwrap();
    }
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(&tmp, std::fs::Permissions::from_mode(0o755)).unwrap();
    }
    std::fs::rename(&tmp, bin).unwrap();
    // exec probe: ETXTBSY right after close+rename is a transient overlayfs
    // state under load — retry until the kernel releases the inode (#549)
    let mut last = None;
    for _ in 0..100 {
        match std::process::Command::new(bin).output() {
            Ok(_) => return,
            Err(e) if e.raw_os_error() == Some(26) => {
                last = Some(e);
                std::thread::sleep(std::time::Duration::from_millis(10));
            }
            Err(e) => panic!("mock {bin:?} not executable: {e}"),
        }
    }
    panic!(
        "mock {bin:?} still ETXTBSY after 100 tries: {}",
        last.unwrap()
    );
}

#[test]
fn mock_executable_sans_etxtbsy_549() {
    // write+rename+exec in a tight loop: on overlayfs a still-closing
    // write FD makes spawn fail with ETXTBSY ("Text file busy") — the
    // sync_all-before-rename in write_executable_mock prevents it (#549).
    let dir = std::env::temp_dir().join(format!("auris-bt-etxtbsy-{}-549", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let bin = dir.join("bluetoothctl-mock");
    for _ in 0..20 {
        write_executable_mock(
            &bin,
            "#!/bin/sh
echo ok
",
        );
        let out = std::process::Command::new(&bin)
            .output()
            .unwrap_or_else(|e| panic!("spawn du mock: {e}"));
        assert_eq!(String::from_utf8_lossy(&out.stdout).trim(), "ok");
    }
    let _ = std::fs::remove_dir_all(&dir);
}
