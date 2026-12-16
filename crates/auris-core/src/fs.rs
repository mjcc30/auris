//! Crash-safe file writes.

use std::fs::{self, OpenOptions};
use std::io::{self, Write};
use std::path::Path;
use std::sync::atomic::{AtomicU32, Ordering};

/// Replaces `path` with `bytes`: temporary file in the same directory (0600 on
/// Unix), flushed to disk, then renamed over the target. An interrupted write
/// leaves the old file intact. The parent directory must exist.
pub fn write_atomic(path: &Path, bytes: &[u8]) -> io::Result<()> {
    // write through a symlinked file instead of replacing the link
    let path = fs::canonicalize(path).unwrap_or_else(|_| path.to_path_buf());
    // unique per call: concurrent writers must not share a temporary file
    static SEQ: AtomicU32 = AtomicU32::new(0);
    let mut tmp = path.clone().into_os_string();
    tmp.push(format!(
        ".{}-{}.tmp",
        std::process::id(),
        SEQ.fetch_add(1, Ordering::Relaxed)
    ));
    let mut opts = OpenOptions::new();
    opts.write(true).create_new(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        opts.mode(0o600);
    }
    let written = opts
        .open(&tmp)
        .and_then(|mut f| {
            f.write_all(bytes)?;
            f.sync_all()
        })
        .and_then(|()| fs::rename(&tmp, &path));
    if written.is_err() {
        let _ = fs::remove_file(&tmp);
    }
    written
}

#[cfg(test)]
mod tests {
    use super::*;

    fn dir(tag: &str) -> std::path::PathBuf {
        let d = std::env::temp_dir().join(format!("auris-atomic-{tag}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&d);
        fs::create_dir_all(&d).unwrap();
        d
    }

    fn names(d: &Path) -> Vec<String> {
        fs::read_dir(d)
            .unwrap()
            .map(|e| e.unwrap().file_name().into_string().unwrap())
            .collect()
    }

    #[test]
    fn replaces_without_touching_the_old_file_597() {
        let d = dir("replace");
        let path = d.join("f");
        write_atomic(&path, b"old").unwrap();
        fs::hard_link(&path, d.join("link")).unwrap();
        write_atomic(&path, b"new").unwrap();
        assert_eq!(fs::read(&path).unwrap(), b"new");
        assert_eq!(fs::read(d.join("link")).unwrap(), b"old");
        assert_eq!(names(&d).len(), 2, "no temporary file left");
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let mode = fs::metadata(&path).unwrap().permissions().mode();
            assert_eq!(mode & 0o777, 0o600);
        }
        let _ = fs::remove_dir_all(&d);
    }

    #[test]
    fn failed_write_leaves_no_temporary_file_597() {
        let d = dir("fail");
        // renaming a file over a directory fails on every platform
        let target = d.join("target");
        fs::create_dir(&target).unwrap();
        assert!(write_atomic(&target, b"x").is_err());
        assert_eq!(names(&d), ["target"]);
        let _ = fs::remove_dir_all(&d);
    }

    #[cfg(unix)]
    #[test]
    fn writes_through_a_symlink_597() {
        let d = dir("link");
        fs::write(d.join("real"), b"old").unwrap();
        std::os::unix::fs::symlink(d.join("real"), d.join("link")).unwrap();
        write_atomic(&d.join("link"), b"new").unwrap();
        assert!(d.join("link").is_symlink());
        assert_eq!(fs::read(d.join("real")).unwrap(), b"new");
        let _ = fs::remove_dir_all(&d);
    }
}
