//! Management of the external Tailscale binaries (#874, remote access #850),
//! same pattern as `ytdlp` (#200): status/install against the Auris-managed
//! bin dir, with the download logic testable through an injected `fetch`
//! (no network in tests). Lives in auris-sources so auris-web stays
//! transport only; the pure helpers and the models are in
//! `auris_core::remote_access`.
//!
//! - `resolve()` follows the order `<data_dir>/bin/tailscale[.exe]` →
//!   `tailscale` on the PATH.
//! - `install()` downloads the official stable static tarball of the host
//!   platform (pkgs.tailscale.com) into `<data_dir>/bin/`, verifying the
//!   SHA256 published next to the tarball before anything is written.
//!   Only Linux ships static tarballs; other platforms must install
//!   Tailscale manually.
//! - `daemon` (#886) supervises a rootless `tailscaled` (userspace
//!   networking, state and socket under `<data_dir>/tailscale`) so the
//!   configure flow works on a headless server without a system daemon.

use std::collections::HashMap;
use std::io::Read;
use std::path::{Path, PathBuf};
use std::time::Duration;

use auris_core::remote_access::{
    PKGS_STABLE, TailscaleInstallReport, TailscaleStatus, binary_member_name,
    latest_version_from_listing, sha256_from_text, tarball_arch, tarball_name,
};
use auris_core::{AurisError, Result, verify_sha256};

const UA: &str = concat!("auris/", env!("CARGO_PKG_VERSION"));

/// Binary file name on disk for a target OS.
fn bin_name(os: &str, daemon: bool) -> &'static str {
    match (os, daemon) {
        ("windows", false) => "tailscale.exe",
        ("windows", true) => "tailscaled.exe",
        (_, false) => "tailscale",
        (_, true) => "tailscaled",
    }
}

/// Path managed by Auris for the CLI of a target OS: `<data_dir>/bin/tailscale[.exe]`.
fn managed_path_for(data_dir: &Path, os: &str) -> PathBuf {
    data_dir.join("bin").join(bin_name(os, false))
}

/// Path managed by Auris for the daemon of a target OS.
fn managed_daemon_path_for(data_dir: &Path, os: &str) -> PathBuf {
    data_dir.join("bin").join(bin_name(os, true))
}

/// Path managed by Auris for this host: `<data_dir>/bin/tailscale[.exe]`.
pub fn managed_path(data_dir: &Path) -> PathBuf {
    managed_path_for(data_dir, std::env::consts::OS)
}

/// Resolves the Tailscale CLI to use: managed binary `<data_dir>/bin/`
/// first, then `tailscale` on the PATH. Returns (path, origin) with
/// origin ∈ {"data", "path"}.
pub fn resolve(data_dir: &Path) -> (PathBuf, &'static str) {
    let managed = managed_path(data_dir);
    if managed.is_file() {
        return (managed, "data");
    }
    (PathBuf::from(bin_name(std::env::consts::OS, false)), "path")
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
    let v = String::from_utf8_lossy(&out.stdout)
        .lines()
        .next()
        .unwrap_or("")
        .trim()
        .to_string();
    if v.is_empty() { None } else { Some(v) }
}

/// Status of the Tailscale binary Auris can use on this host.
pub fn status(data_dir: &Path) -> TailscaleStatus {
    let (path, source) = resolve(data_dir);
    let version = probe_version(&path);
    TailscaleStatus {
        installed: version.is_some(),
        version,
        path: path.display().to_string(),
        source,
        managed_path: managed_path(data_dir).display().to_string(),
    }
}

/// `tailscale`/`tailscaled` members of a static tarball, in memory.
fn extract_binaries(tgz: &[u8]) -> Result<HashMap<&'static str, Vec<u8>>> {
    let gz = flate2::read::GzDecoder::new(tgz);
    let mut archive = tar::Archive::new(gz);
    let mut out = HashMap::new();
    let entries = archive
        .entries()
        .map_err(|e| AurisError::other(format!("reading the tarball: {e}")))?;
    for entry in entries {
        let mut entry =
            entry.map_err(|e| AurisError::other(format!("reading a tarball member: {e}")))?;
        let path = entry
            .path()
            .map_err(|e| AurisError::other(format!("reading a member path: {e}")))?
            .to_string_lossy()
            .into_owned();
        if let Some(name) = binary_member_name(&path) {
            let mut buf = Vec::new();
            entry
                .read_to_end(&mut buf)
                .map_err(|e| AurisError::other(format!("reading member {path}: {e}")))?;
            out.insert(name, buf);
        }
    }
    Ok(out)
}

/// Atomic write of a binary: temporary file next to `dst` then rename,
/// executable bit on unix.
fn write_binary(dst: &Path, bytes: &[u8]) -> Result<()> {
    let bin_dir = dst
        .parent()
        .ok_or_else(|| AurisError::Storage(format!("no parent directory for {}", dst.display())))?;
    std::fs::create_dir_all(bin_dir)
        .map_err(|e| AurisError::Storage(format!("creating {bin_dir:?}: {e}")))?;
    let name = dst
        .file_name()
        .ok_or_else(|| AurisError::Storage(format!("no file name for {}", dst.display())))?;
    let tmp = bin_dir.join(format!(".{}.tmp", name.to_string_lossy()));
    std::fs::write(&tmp, bytes)
        .map_err(|e| AurisError::Storage(format!("writing the binary: {e}")))?;
    std::fs::rename(&tmp, dst)
        .map_err(|e| AurisError::Storage(format!("replacing the binary: {e}")))?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(dst, std::fs::Permissions::from_mode(0o755))
            .map_err(|e| AurisError::Storage(format!("chmod +x: {e}")))?;
    }
    Ok(())
}

/// Downloads the official stable static tarball for (`os`, `arch`) into
/// `<data_dir>/bin/` through `fetch` (injected in tests: no network). The
/// tarball SHA256 is verified against the `.sha256` published next to it
/// before anything is written (#874).
pub fn install_with(
    data_dir: &Path,
    os: &str,
    arch: &str,
    fetch: &dyn Fn(&str) -> Result<Vec<u8>>,
) -> Result<TailscaleInstallReport> {
    let tar_arch = tarball_arch(os, arch).ok_or_else(|| {
        AurisError::other(format!(
            "no official static Tailscale tarball for {os}/{arch} — install Tailscale manually (https://tailscale.com/download)"
        ))
    })?;

    let listing = fetch(PKGS_STABLE)?;
    let listing = String::from_utf8_lossy(&listing);
    let release = latest_version_from_listing(&listing).ok_or_else(|| {
        AurisError::other("could not read the latest Tailscale version from pkgs.tailscale.com")
    })?;
    let name = tarball_name(&release, tar_arch);
    let url = format!("{PKGS_STABLE}{name}");

    let bytes = fetch(&url)?;
    let sums = fetch(&format!("{url}.sha256"))?;
    let sums = String::from_utf8_lossy(&sums);
    let expected = sha256_from_text(&sums)
        .ok_or_else(|| AurisError::other(format!("no sha256 published for {name}")))?;
    verify_sha256(&bytes, &expected)?;

    let members = extract_binaries(&bytes)?;
    let cli = members.get("tailscale").ok_or_else(|| {
        AurisError::other(format!("{name} does not contain the tailscale binary"))
    })?;
    let dst = managed_path_for(data_dir, os);
    write_binary(&dst, cli)?;
    if let Some(daemon) = members.get("tailscaled") {
        write_binary(&managed_daemon_path_for(data_dir, os), daemon)?;
    }

    let version = probe_version(&dst);
    tracing::info!(
        "Tailscale {release} installed in {} (sha256 verified)",
        dst.display()
    );
    Ok(TailscaleInstallReport {
        installed: version.is_some(),
        version,
        path: dst.display().to_string(),
        release,
    })
}

/// Downloads the official stable static tarball for this host into
/// `<data_dir>/bin/` (HTTP).
pub fn install(data_dir: &Path) -> Result<TailscaleInstallReport> {
    let client = reqwest::blocking::Client::builder()
        .user_agent(UA)
        .timeout(Duration::from_secs(300))
        .build()
        .map_err(|e| AurisError::other(format!("building the HTTP client: {e}")))?;
    let fetch = |url: &str| -> Result<Vec<u8>> {
        client
            .get(url)
            .send()
            .and_then(|r| r.error_for_status())
            .and_then(|r| r.bytes())
            .map(|b| b.to_vec())
            .map_err(|e| AurisError::Network(format!("GET {url}: {e}")))
    };
    install_with(
        data_dir,
        std::env::consts::OS,
        std::env::consts::ARCH,
        &fetch,
    )
}

/// Path managed by Auris for the daemon of this host:
/// `<data_dir>/bin/tailscaled[.exe]`.
pub fn managed_daemon_path(data_dir: &Path) -> PathBuf {
    managed_daemon_path_for(data_dir, std::env::consts::OS)
}

/// CLI candidates, the Auris-managed binary first (#874, #886): a Tailscale
/// installed from the panel is not on the PATH, so it must come before the
/// system locations.
pub fn cli_candidates(data_dir: &Path) -> Vec<String> {
    let mut v = vec![managed_path(data_dir).display().to_string()];
    v.extend(CLI_CANDIDATES.iter().map(|s| s.to_string()));
    v
}

/// `tailscaled` candidates, the Auris-managed binary first (#886).
pub fn daemon_candidates(data_dir: &Path) -> Vec<String> {
    let mut v = vec![managed_daemon_path(data_dir).display().to_string()];
    v.extend(DAEMON_CANDIDATES.iter().map(|s| s.to_string()));
    v
}

/// System CLI locations, after the managed binary (Windows and macOS do not
/// always put the CLI on the PATH of a service).
const CLI_CANDIDATES: [&str; 3] = [
    "tailscale",
    r"C:\Program Files\Tailscale\tailscale.exe",
    "/Applications/Tailscale.app/Contents/MacOS/Tailscale",
];

/// System daemon locations, after the managed binary.
const DAEMON_CANDIDATES: [&str; 2] = ["tailscaled", r"C:\Program Files\Tailscale\tailscaled.exe"];

pub mod daemon;

#[cfg(test)]
mod tests;
