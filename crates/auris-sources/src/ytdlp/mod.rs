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

pub(crate) mod run;

use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::time::{Duration, Instant};

use auris_core::{AurisError, MutexExt, Result, verify_sha256};
use serde::Serialize;

/// yt-dlp release pages. Not the REST API: it refuses an address past 60
/// requests an hour, while these links keep answering (#1077).
const RELEASES: &str = "https://github.com/yt-dlp/yt-dlp/releases";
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
        // #889: armv7l is only released as a .zip bundle now; the zipapp
        // runs on the device's python3 (>= 3.10).
        ("linux", "arm") => Some("yt-dlp"),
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

/// Longest `--version`: 1.6 s on a PC, the program unpacks itself first.
const VERSION_LIMIT: Duration = Duration::from_secs(60);

/// Runs `<binary> --version`; `None` if the binary is missing, fails or hangs.
pub fn probe_version(path: &Path) -> Option<String> {
    let mut command = std::process::Command::new(path);
    let out = run::output_within(command.arg("--version"), VERSION_LIMIT).ok()?;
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

/// Downloads the latest yt-dlp release into `<data_dir>/bin/` (HTTP).
pub fn install(data_dir: &Path) -> Result<InstallReport> {
    install_from(data_dir, RELEASES)
}

/// `install` from the release pages at `releases` (a local server in tests).
/// The latest tag is resolved once, so the binary and `SHA2-256SUMS` come from
/// the same release. The SHA256 is verified before anything is written (#832).
fn install_from(data_dir: &Path, releases: &str) -> Result<InstallReport> {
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
    let send = |request: reqwest::blocking::RequestBuilder, url: &str| {
        request
            .send()
            .and_then(|r| r.error_for_status())
            .map_err(|e| AurisError::Network(crate::get_error(url, e)))
    };

    // "<releases>/latest" redirects to "<releases>/tag/<tag>".
    let latest = format!("{releases}/latest");
    let page = send(client.head(&latest), &latest)?;
    let tag = page
        .url()
        .as_str()
        .strip_prefix(&format!("{releases}/tag/"))
        .filter(|t| !t.is_empty() && !t.contains(['/', '?', '#']))
        .ok_or_else(|| {
            AurisError::other(format!("no latest yt-dlp version announced at {latest}"))
        })?
        .to_string();

    let download = |name: &str| -> Result<Vec<u8>> {
        let url = format!("{releases}/download/{tag}/{name}");
        send(client.get(&url), &url)?
            .bytes()
            .map(|b| b.to_vec())
            .map_err(|e| AurisError::Network(crate::get_error(&url, e)))
    };
    let bytes = download(asset)?;
    let sums = download(SUMS_ASSET)?;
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

/// A failed auto-install is not retried for this long (#832): each retry
/// would download the release again for every skipped track.
pub const RETRY_COOLDOWN: Duration = Duration::from_secs(10 * 60);

/// One-at-a-time auto-install state (#832).
pub struct Installer {
    lock: Mutex<()>,
    last_failure: Mutex<Option<Instant>>,
    cooldown: Duration,
}

impl Installer {
    pub const fn new(cooldown: Duration) -> Self {
        Self {
            lock: Mutex::new(()),
            last_failure: Mutex::new(None),
            cooldown,
        }
    }

    /// Ensures a managed yt-dlp exists, running `install` at most once at a
    /// time: concurrent callers wait for the ongoing install, then re-check.
    /// The caller blocks inside this call while the install runs (the track
    /// waits). A failure is reported at once for `cooldown`, then retried.
    pub fn ensure(
        &self,
        data_dir: &Path,
        install: impl FnOnce(&Path) -> Result<InstallReport>,
    ) -> Result<()> {
        if managed_path(data_dir).is_file() {
            return Ok(());
        }
        let _guard = self.lock.lock_or_recover();
        // Installed from the settings or by a concurrent caller while waiting.
        if managed_path(data_dir).is_file() {
            return Ok(());
        }
        if let Some(at) = *self.last_failure.lock_or_recover()
            && at.elapsed() < self.cooldown
        {
            return Err(AurisError::other(format!(
                "installation automatique de yt-dlp déjà tentée il y a moins de {} min \
                 et en échec — nouvel essai plus tard, ou installation depuis les Réglages",
                self.cooldown.as_secs() / 60
            )));
        }
        match install(data_dir) {
            Ok(_) => Ok(()),
            Err(e) => {
                *self.last_failure.lock_or_recover() = Some(Instant::now());
                Err(e)
            }
        }
    }
}

/// The process-wide auto-installer (#832).
pub static AUTO_INSTALL: Installer = Installer::new(RETRY_COOLDOWN);

/// Auto-installs yt-dlp into the managed directory (`AURIS_DATA_DIR`,
/// exported at startup). Called at the first YouTube need when no binary
/// was found; one install at a time, the caller waits inside.
pub fn ensure_auto_installed() -> Result<()> {
    let dir = std::env::var("AURIS_DATA_DIR").map_err(|_| {
        AurisError::other(
            "yt-dlp introuvable et AURIS_DATA_DIR non défini — installation automatique \
             impossible ; installez yt-dlp ou renseignez AURIS_YTDLP",
        )
    })?;
    AUTO_INSTALL.ensure(Path::new(&dir), install)
}

#[cfg(test)]
mod tests;
