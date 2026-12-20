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

use auris_core::{AurisError, Result, verify_sha256};
use serde::Serialize;

/// GitHub API: latest yt-dlp release.
const RELEASE_API: &str = "https://api.github.com/repos/yt-dlp/yt-dlp/releases/latest";
/// Checksums asset published with every release.
const SUMS_ASSET: &str = "SHA2-256SUMS";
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

/// Expected sha256 of `asset` in a `SHA2-256SUMS` document (coreutils
/// format: `<64 hex>  <name>`, `<64 hex> *<name>` or `./<name>`).
pub fn expected_sha256(sums: &str, asset: &str) -> Option<String> {
    sums.lines().find_map(|line| {
        let mut parts = line.split_whitespace();
        let hex = parts.next()?;
        let raw = parts.next()?;
        let name = raw.strip_prefix('*').unwrap_or(raw);
        let name = name.strip_prefix("./").unwrap_or(name);
        (name == asset && hex.len() == 64 && hex.chars().all(|c| c.is_ascii_hexdigit()))
            .then(|| hex.to_string())
    })
}

/// `browser_download_url` of the asset `name` in a release document.
fn download_url(rel: &serde_json::Value, name: &str, tag: &str) -> Result<String> {
    rel["assets"]
        .as_array()
        .and_then(|a| a.iter().find(|x| x["name"].as_str() == Some(name)))
        .and_then(|x| x["browser_download_url"].as_str())
        .map(str::to_string)
        .ok_or_else(|| AurisError::other(format!("asset {name} introuvable dans la release {tag}")))
}

/// Downloads the latest yt-dlp release into `<data_dir>/bin/` through
/// `fetch` (injected in tests: no network). The asset SHA256 is verified
/// against the release's `SHA2-256SUMS` before anything is written (#832).
pub fn install_with(
    data_dir: &Path,
    fetch: &dyn Fn(&str) -> Result<Vec<u8>>,
) -> Result<InstallReport> {
    let os = std::env::consts::OS;
    let arch = std::env::consts::ARCH;
    let asset = asset_for_platform(os, arch).ok_or_else(|| {
        AurisError::other(format!(
            "pas d'asset yt-dlp précompilé pour {os}/{arch} — installez-le manuellement \
             (https://github.com/yt-dlp/yt-dlp#installation)"
        ))
    })?;

    // Latest release via the GitHub API (resolves the tag + asset URLs).
    let rel: serde_json::Value = serde_json::from_slice(&fetch(RELEASE_API)?)
        .map_err(|e| AurisError::other(format!("lecture de la release: {e}")))?;
    let tag = rel["tag_name"].as_str().unwrap_or("").to_string();
    let asset_url = download_url(&rel, asset, &tag)?;
    let sums_url = download_url(&rel, SUMS_ASSET, &tag)?;

    let bytes = fetch(&asset_url)?;
    let sums = fetch(&sums_url)?;
    let sums = String::from_utf8_lossy(&sums);
    let expected = expected_sha256(&sums, asset).ok_or_else(|| {
        AurisError::other(format!(
            "SHA2-256SUMS de la release {tag} sans empreinte pour {asset}"
        ))
    })?;
    verify_sha256(&bytes, &expected)?;

    write_binary(data_dir, os, &bytes)?;

    let dst = managed_path(data_dir);
    let version = probe_version(&dst);
    tracing::info!(
        "yt-dlp {tag} installé dans {} (sha256 vérifié)",
        dst.display()
    );
    Ok(InstallReport {
        installed: version.is_some(),
        version,
        path: dst.display().to_string(),
        asset: asset.to_string(),
        release: tag,
    })
}

/// Downloads the latest yt-dlp release into `<data_dir>/bin/` (HTTP).
pub fn install(data_dir: &Path) -> Result<InstallReport> {
    let client = reqwest::blocking::Client::builder()
        .user_agent(UA)
        .timeout(Duration::from_secs(120))
        .build()
        .map_err(|e| AurisError::other(format!("création du client HTTP: {e}")))?;
    let fetch = |url: &str| -> Result<Vec<u8>> {
        client
            .get(url)
            .send()
            .and_then(|r| r.error_for_status())
            .and_then(|r| r.bytes())
            .map(|b| b.to_vec())
            .map_err(|e| AurisError::Network(format!("GET {url}: {e}")))
    };
    install_with(data_dir, &fetch)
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

    fn temp_dir(tag: &str) -> PathBuf {
        std::env::temp_dir().join(format!("auris-ytdlp-{tag}-{}", uuid::Uuid::new_v4()))
    }

    fn sha256_hex(bytes: &[u8]) -> String {
        use sha2::Digest;
        auris_core::to_hex(&sha2::Sha256::digest(bytes))
    }

    fn release_json(asset: &str) -> Vec<u8> {
        serde_json::to_vec(&serde_json::json!({
            "tag_name": "2026.01.01",
            "assets": [
                { "name": asset, "browser_download_url": "https://example.test/asset" },
                { "name": "SHA2-256SUMS", "browser_download_url": "https://example.test/sums" }
            ]
        }))
        .unwrap()
    }

    /// Fetch double answering the release API, the asset and the sums.
    fn fetch_ok(asset: &str, binary: &[u8], sums: String) -> impl Fn(&str) -> Result<Vec<u8>> {
        let binary = binary.to_vec();
        move |url: &str| match url {
            RELEASE_API => Ok(release_json(asset)),
            "https://example.test/asset" => Ok(binary.clone()),
            "https://example.test/sums" => Ok(sums.clone().into_bytes()),
            other => Err(AurisError::other(format!("URL inattendue: {other}"))),
        }
    }

    fn platform_asset() -> &'static str {
        asset_for_platform(std::env::consts::OS, std::env::consts::ARCH).unwrap()
    }

    #[test]
    fn expected_sha256_trouve_l_empreinte_de_l_asset_832() {
        let a = "a".repeat(64);
        let b = "b".repeat(64);
        let sums = format!("{a}  yt-dlp.exe\n{a} *yt-dlp\n{b}  ./yt-dlp_macos\n");
        assert_eq!(expected_sha256(&sums, "yt-dlp.exe"), Some(a.clone()));
        assert_eq!(expected_sha256(&sums, "yt-dlp"), Some(a));
        assert_eq!(expected_sha256(&sums, "yt-dlp_macos"), Some(b));
        assert_eq!(expected_sha256(&sums, "yt-dlp_linux_armv7l"), None);
        assert_eq!(expected_sha256("", "yt-dlp"), None);
        assert_eq!(expected_sha256("xyz  yt-dlp\n", "yt-dlp"), None);
    }

    #[test]
    fn install_with_verifie_le_sha256_puis_ecrit_le_binaire_832() {
        let dir = temp_dir("ok");
        let asset = platform_asset();
        let binary: &[u8] = b"fake yt-dlp binary";
        let sums = format!("{}  {asset}\n", sha256_hex(binary));
        let report = install_with(&dir, &fetch_ok(asset, binary, sums)).unwrap();
        assert_eq!(report.release, "2026.01.01");
        assert_eq!(report.asset, asset);
        assert_eq!(std::fs::read(managed_path(&dir)).unwrap(), binary);
        let tmp = dir
            .join("bin")
            .join(format!(".{}.tmp", bin_name(std::env::consts::OS)));
        assert!(!tmp.exists(), "pas de fichier temporaire résiduel");
    }

    #[test]
    fn install_with_rejette_un_telechargement_corrompu_832() {
        let dir = temp_dir("corrupt");
        let asset = platform_asset();
        // the sums announce another content than the downloaded bytes
        let sums = format!("{}  {asset}\n", sha256_hex(b"autre contenu"));
        let err = install_with(&dir, &fetch_ok(asset, b"fake yt-dlp binary", sums))
            .unwrap_err()
            .to_string();
        assert!(err.contains("sha256"), "{err}");
        assert!(!managed_path(&dir).exists(), "rien n'est écrit");
    }

    #[test]
    fn install_with_exige_l_empreinte_dans_les_sums_832() {
        let dir = temp_dir("nosums");
        let asset = platform_asset();
        let sums = format!("{}  autre-asset\n", sha256_hex(b"x"));
        let err = install_with(&dir, &fetch_ok(asset, b"fake", sums))
            .unwrap_err()
            .to_string();
        assert!(err.contains("SHA2-256SUMS"), "{err}");
        assert!(!managed_path(&dir).exists());
    }

    #[test]
    fn install_with_propage_un_echec_de_telechargement_832() {
        let dir = temp_dir("fail");
        let asset = platform_asset();
        let fetch = |url: &str| -> Result<Vec<u8>> {
            match url {
                RELEASE_API => Ok(release_json(asset)),
                _ => Err(AurisError::Network("réseau coupé".into())),
            }
        };
        let err = install_with(&dir, &fetch).unwrap_err().to_string();
        assert!(err.contains("réseau coupé"), "{err}");
        assert!(!managed_path(&dir).exists());
    }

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
