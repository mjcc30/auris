//! Discovery of removable drives (USB sticks, external disks) mounted by the OS.
//!
//! - Linux: `/media/<user>/*`, `/run/media/<user>/*`, `/mnt/*`
//! - macOS: `/Volumes/*` (except the system disk)
//! - Windows: drive letters `A:`..`Z:` (except the system drive)

use std::path::{Path, PathBuf};

use serde::Serialize;

/// A detected removable mount.
#[derive(Debug, Clone, Serialize)]
pub struct MountInfo {
    pub label: String,
    pub path: String,
}

/// Removable mount roots depending on the OS.
pub fn media_roots() -> Vec<PathBuf> {
    #[cfg(target_os = "linux")]
    {
        let mut roots = Vec::new();
        if let Some(home) = std::env::var_os("HOME") {
            let home = PathBuf::from(home);
            let user = std::env::var("USER")
                .ok()
                .or_else(|| home.file_name().map(|u| u.to_string_lossy().into_owned()))
                .unwrap_or_default();
            roots.push(home.join("media").join(&user));
            roots.push(PathBuf::from("/run/media").join(&user));
            roots.push(home.join("media"));
        }
        roots.push(PathBuf::from("/media"));
        roots.push(PathBuf::from("/mnt"));
        roots
    }
    #[cfg(target_os = "macos")]
    {
        vec![PathBuf::from("/Volumes")]
    }
    #[cfg(target_os = "windows")]
    {
        Vec::new() // drive letters are probed directly
    }
    #[cfg(not(any(target_os = "linux", target_os = "macos", target_os = "windows")))]
    {
        Vec::new()
    }
}

/// Lists the subdirectories of a mount root (one level).
pub fn scan_media_dir(root: &Path) -> Vec<MountInfo> {
    let mut out = Vec::new();
    if let Ok(rd) = std::fs::read_dir(root) {
        for e in rd.flatten() {
            let p = e.path();
            if crate::entry_is_dir(&e) {
                let label = e.file_name().to_string_lossy().to_string();
                // macOS: skip the system disk
                #[cfg(target_os = "macos")]
                if label == "Macintosh HD" {
                    continue;
                }
                out.push(MountInfo {
                    label,
                    path: p.to_string_lossy().replace('\\', "/"),
                });
            }
        }
    }
    out.sort_by_key(|a| a.label.to_lowercase());
    out
}

/// Probes Windows drive letters `A:`..`Z:` (except the system drive).
#[cfg(target_os = "windows")]
pub fn scan_windows_drives() -> Vec<MountInfo> {
    let sys = std::env::var("SystemDrive").unwrap_or_else(|_| "C:".into());
    let mut out = Vec::new();
    for letter in b'A'..=b'Z' {
        let path = format!("{}:\\", letter as char);
        if path.starts_with(&sys) {
            continue;
        }
        if Path::new(&path).is_dir() {
            out.push(MountInfo {
                label: format!("{} ({})", path.trim_end_matches('\\'), letter as char),
                path: path.replace('\\', "/"),
            });
        }
    }
    out
}

/// Discovers all removable mounts known to the OS.
pub fn discover_removable() -> Vec<MountInfo> {
    #[cfg(target_os = "windows")]
    {
        scan_windows_drives()
    }
    #[cfg(not(target_os = "windows"))]
    {
        let mut out = Vec::new();
        for root in media_roots() {
            // a share that hangs may be mounted on the root itself (#1011)
            let dir = root.clone();
            out.extend(crate::on_folder(&root, move || scan_media_dir(&dir)).unwrap_or_default());
        }
        // dedup (e.g. /media/user and /media may hold the same links)
        out.sort_by(|a, b| a.path.cmp(&b.path));
        out.dedup_by(|a, b| a.path == b.path);
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tmp(tag: &str) -> PathBuf {
        let nanos = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        std::env::temp_dir().join(format!("auris-usb-{tag}-{}-{nanos}", std::process::id()))
    }

    #[test]
    fn scan_media_dir_liste_les_dossiers() {
        let root = tmp("scan");
        std::fs::create_dir_all(root.join("CLE-USB")).unwrap();
        std::fs::create_dir_all(root.join("Disque Externe")).unwrap();
        std::fs::write(root.join("fichier.txt"), b"pas un montage").unwrap();
        let mounts = scan_media_dir(&root);
        assert_eq!(mounts.len(), 2);
        assert_eq!(mounts[0].label, "CLE-USB");
        assert_eq!(mounts[1].label, "Disque Externe");
        assert!(mounts[0].path.contains("CLE-USB"));
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn scan_media_dir_racine_inexistante() {
        let root = tmp("nope");
        assert!(scan_media_dir(&root).is_empty());
    }

    #[test]
    fn discover_ne_panique() {
        // does not error out, even with no drive plugged in
        let _ = discover_removable();
    }
}
