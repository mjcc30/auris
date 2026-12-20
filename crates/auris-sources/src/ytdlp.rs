//! Management of the external `yt-dlp` binary (#200, YouTube source #87).
//!
//! - `resolve()` follows the order env `AURIS_YTDLP` → `<data_dir>/bin/yt-dlp[.exe]`
//!   → `yt-dlp` on the PATH; the YouTube source resolves the same way.
//! - `install()` downloads the latest yt-dlp GitHub release into
//!   `<data_dir>/bin/` (`AURIS_DATA_DIR` is exported at startup, so the
//!   YouTube source finds this binary without configuring anything).
//! - `asset_for_platform()`: release asset name by OS/arch (unit-tested).
//!
//! This lives in `auris-sources`, not `auris-web`, so the YouTube source can
//! reuse it (#832: auto-install at the first YouTube need).

use std::path::{Path, PathBuf};
use std::time::Duration;

use auris_core::{AurisError, Result};
use serde::Serialize;

/// GitHub API: latest yt-dlp release.
const RELEASE_API: &str = "https://api.github.com/repos/yt-dlp/yt-dlp/releases/latest";
const UA: &str = concat!("auris/", env!("CARGO_PKG_VERSION"));

/// Name of the yt-dlp binary asset for a platform (OS, arch), if prebuilt.
pub fn asset_for_platform(os: &str, arch: &str) -> Option<&'static str> {
    match (os, arch) {
        ("windows", _) => Some("yt-dlp.exe"),
        ("macos", _) => Some("yt-dlp_macos"),
        ("linux", "x86_64") => Some("yt-dlp"),
        ("linux", "aarch64") => Some("yt-dlp_linux_aarch64"),
        ("linux", "arm") => Some("yt-dlp_linux_armv7l"),
        _ => None,
    }
}

/// Binary name on disk for this OS.
fn bin_name(os: &str) -> &'static str {
    if os == "windows" {
        "yt-dlp.exe"
    } else {
        "yt-dlp"
    }
}

/// Path managed by Auris: `<data_dir>/bin/yt-dlp[.exe]`.
pub fn managed_path(data_dir: &Path) -> PathBuf {
    data_dir.join("bin").join(bin_name(std::env::consts::OS))
}

/// Resolves the yt-dlp binary to use (same order as the YouTube source #87):
/// env `AURIS_YTDLP` → managed binary `<data_dir>/bin/` → `yt-dlp` on the PATH.
/// Returns (path, origin) with origin ∈ {"env", "data", "path"}.
pub fn resolve(data_dir: &Path) -> (PathBuf, &'static str) {
    if let Ok(p) = std::env::var("AURIS_YTDLP") {
        let p = p.trim();
        if !p.is_empty() {
            return (PathBuf::from(p), "env");
        }
    }
    let managed = managed_path(data_dir);
    if managed.is_file() {
        return (managed, "data");
    }
    (PathBuf::from(bin_name(std::env::consts::OS)), "path")
}

/// Runs `<binary> --version`; `None` if the binary is missing or fails.
pub fn probe_version(path: &Path) -> Option<String> {
    let out = std::process::Command::new(path)
        .arg("--version")
        .output()
        .ok()?;
    if !out.status.success() {
        return None;
    }
    let v = String::from_utf8_lossy(&out.stdout).trim().to_string();
    if v.is_empty() { None } else { Some(v) }
}

#[derive(Debug, Clone, Serialize)]
pub struct StatusReport {
    /// Binary found and `--version` answered.
    pub installed: bool,
    pub version: Option<String>,
    /// Path actually used.
    pub path: String,
    /// Origin: "env" (AURIS_YTDLP), "data" (`<data_dir>/bin`) or "path" (PATH).
    pub source: &'static str,
    /// Path managed by Auris, where `install` will write the binary.
    pub managed_path: String,
}

pub fn status(data_dir: &Path) -> StatusReport {
    let (path, source) = resolve(data_dir);
    let version = probe_version(&path);
    StatusReport {
        installed: version.is_some(),
        version,
        path: path.display().to_string(),
        source,
        managed_path: managed_path(data_dir).display().to_string(),
    }
}

#[derive(Debug, Clone, Serialize)]
pub struct InstallReport {
    pub installed: bool,
    pub version: Option<String>,
    pub path: String,
    /// Downloaded asset (e.g. "yt-dlp.exe").
    pub asset: String,
    /// Release tag (e.g. "2025.01.01").
    pub release: String,
}

/// Downloads the latest yt-dlp release into `<data_dir>/bin/`.
pub fn install(data_dir: &Path) -> Result<InstallReport> {
    let os = std::env::consts::OS;
    let arch = std::env::consts::ARCH;
    let asset = asset_for_platform(os, arch).ok_or_else(|| {
        AurisError::other(format!(
            "pas d'asset yt-dlp précompilé pour {os}/{arch} — installez-le manuellement \
             (https://github.com/yt-dlp/yt-dlp#installation)"
        ))
    })?;
    let client = reqwest::blocking::Client::builder()
        .user_agent(UA)
        .timeout(Duration::from_secs(120))
        .build()
        .map_err(|e| AurisError::other(format!("création du client HTTP: {e}")))?;

    // Latest release via the GitHub API (resolves the tag + asset URL).
    let rel: serde_json::Value = client
        .get(RELEASE_API)
        .send()
        .map_err(|e| AurisError::Network(format!("requête API GitHub: {e}")))?
        .error_for_status()
        .map_err(|e| AurisError::Network(format!("API GitHub en erreur: {e}")))?
        .json()
        .map_err(|e| AurisError::other(format!("lecture de la release: {e}")))?;
    let tag = rel["tag_name"].as_str().unwrap_or("").to_string();
    let url = rel["assets"]
        .as_array()
        .and_then(|a| a.iter().find(|x| x["name"].as_str() == Some(asset)))
        .and_then(|x| x["browser_download_url"].as_str())
        .ok_or_else(|| {
            AurisError::other(format!("asset {asset} introuvable dans la release {tag}"))
        })?
        .to_string();

    let bytes = client
        .get(&url)
        .send()
        .map_err(|e| AurisError::Network(format!("téléchargement de l'asset: {e}")))?
        .error_for_status()
        .map_err(|e| AurisError::Network(format!("téléchargement en erreur: {e}")))?
        .bytes()
        .map_err(|e| AurisError::Network(format!("lecture du binaire: {e}")))?;

    write_binary(data_dir, os, &bytes)?;

    let dst = managed_path(data_dir);
    let version = probe_version(&dst);
    tracing::info!("yt-dlp {tag} installé dans {}", dst.display());
    Ok(InstallReport {
        installed: version.is_some(),
        version,
        path: dst.display().to_string(),
        asset: asset.to_string(),
        release: tag,
    })
}

/// Atomic write of the binary into `<data_dir>/bin/`: temporary file then
/// rename, executable bit on unix.
fn write_binary(data_dir: &Path, os: &str, bytes: &[u8]) -> Result<()> {
    let bin_dir = data_dir.join("bin");
    std::fs::create_dir_all(&bin_dir)
        .map_err(|e| AurisError::Storage(format!("création de <data_dir>/bin: {e}")))?;
    let name = bin_name(os);
    let tmp = bin_dir.join(format!(".{name}.tmp"));
    let dst = bin_dir.join(name);
    std::fs::write(&tmp, bytes)
        .map_err(|e| AurisError::Storage(format!("écriture du binaire: {e}")))?;
    std::fs::rename(&tmp, &dst)
        .map_err(|e| AurisError::Storage(format!("remplacement du binaire: {e}")))?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(&dst, std::fs::Permissions::from_mode(0o755))
            .map_err(|e| AurisError::Storage(format!("chmod +x: {e}")))?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn asset_windows() {
        assert_eq!(asset_for_platform("windows", "x86_64"), Some("yt-dlp.exe"));
        assert_eq!(asset_for_platform("windows", "aarch64"), Some("yt-dlp.exe"));
    }

    #[test]
    fn asset_macos() {
        assert_eq!(asset_for_platform("macos", "x86_64"), Some("yt-dlp_macos"));
        assert_eq!(asset_for_platform("macos", "aarch64"), Some("yt-dlp_macos"));
    }

    #[test]
    fn asset_linux() {
        assert_eq!(asset_for_platform("linux", "x86_64"), Some("yt-dlp"));
        assert_eq!(
            asset_for_platform("linux", "aarch64"),
            Some("yt-dlp_linux_aarch64")
        );
        assert_eq!(
            asset_for_platform("linux", "arm"),
            Some("yt-dlp_linux_armv7l")
        );
    }

    #[test]
    fn asset_inconnu() {
        assert_eq!(asset_for_platform("freebsd", "x86_64"), None);
        assert_eq!(asset_for_platform("linux", "riscv64"), None);
    }

    #[test]
    fn bin_name_par_os() {
        assert_eq!(bin_name("windows"), "yt-dlp.exe");
        assert_eq!(bin_name("linux"), "yt-dlp");
        assert_eq!(bin_name("macos"), "yt-dlp");
    }

    #[test]
    fn managed_path_se_termine_par_bin() {
        let p = managed_path(Path::new("/tmp/auris-data"));
        assert!(p.ends_with("bin/yt-dlp") || p.ends_with("bin\\yt-dlp.exe"));
    }

    #[test]
    fn status_sans_binaire() {
        // Without AURIS_YTDLP and without a managed binary, "yt-dlp" from the PATH may exist
        // on the CI machine: we just check the contract coherence.
        let st = status(Path::new("/tmp/auris-inexistant-zzz"));
        assert_eq!(
            st.source == "data",
            st.path.contains("auris-inexistant-zzz")
        );
        assert_eq!(st.installed, st.version.is_some());
    }
}
