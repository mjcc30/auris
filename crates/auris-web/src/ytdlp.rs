//! Gestion du binaire externe `yt-dlp` depuis les réglages (#200, source YouTube #87).
//!
//! - `status()` résout le binaire (env `AURIS_YTDLP` → `<data_dir>/bin/yt-dlp[.exe]`
//!   → `yt-dlp` sur le PATH) et exécute `--version`.
//! - `install()` télécharge la dernière release GitHub de yt-dlp dans
//!   `<data_dir>/bin/` (l'env `AURIS_DATA_DIR` est exporté au démarrage, la source
//!   YouTube trouve donc ce binaire sans rien configurer).
//! - `asset_for_platform()` : nom d'asset release selon OS/arch (testé unitairement).

use std::path::{Path, PathBuf};
use std::time::Duration;

use anyhow::{Context, Result};
use axum::{extract::State, Json};
use serde::Serialize;

use crate::AppState;

/// API GitHub : dernière release de yt-dlp.
const RELEASE_API: &str = "https://api.github.com/repos/yt-dlp/yt-dlp/releases/latest";
const UA: &str = concat!("auris/", env!("CARGO_PKG_VERSION"));

/// Nom de l'asset binaire yt-dlp pour une plateforme (OS, arch), si précompilé.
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

/// Nom du binaire sur le disque pour cet OS.
fn bin_name(os: &str) -> &'static str {
    if os == "windows" {
        "yt-dlp.exe"
    } else {
        "yt-dlp"
    }
}

/// Chemin géré par Auris : `<data_dir>/bin/yt-dlp[.exe]`.
pub fn managed_path(data_dir: &Path) -> PathBuf {
    data_dir.join("bin").join(bin_name(std::env::consts::OS))
}

/// Résout le binaire yt-dlp à utiliser (même ordre que la source YouTube #87) :
/// env `AURIS_YTDLP` → binaire géré `<data_dir>/bin/` → `yt-dlp` sur le PATH.
/// Retourne (chemin, origine) avec origine ∈ {"env", "data", "path"}.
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

/// Exécute `<binaire> --version` ; `None` si le binaire est absent ou en échec.
fn probe_version(path: &Path) -> Option<String> {
    let out = std::process::Command::new(path)
        .arg("--version")
        .output()
        .ok()?;
    if !out.status.success() {
        return None;
    }
    let v = String::from_utf8_lossy(&out.stdout).trim().to_string();
    if v.is_empty() {
        None
    } else {
        Some(v)
    }
}

#[derive(Serialize)]
pub struct YtdlpStatus {
    /// Binaire trouvé et `--version` a répondu.
    pub installed: bool,
    pub version: Option<String>,
    /// Chemin effectivement utilisé.
    pub path: String,
    /// Origin: "env" (AURIS_YTDLP), "data" (`<data_dir>/bin`) or "path" (PATH).
    pub source: &'static str,
    /// Chemin géré par Auris, là où `install` écrira le binaire.
    pub managed_path: String,
}

pub fn status(data_dir: &Path) -> YtdlpStatus {
    let (path, source) = resolve(data_dir);
    let version = probe_version(&path);
    YtdlpStatus {
        installed: version.is_some(),
        version,
        path: path.display().to_string(),
        source,
        managed_path: managed_path(data_dir).display().to_string(),
    }
}

#[derive(Serialize)]
pub struct YtdlpInstall {
    pub installed: bool,
    pub version: Option<String>,
    pub path: String,
    /// Asset téléchargé (ex. « yt-dlp.exe »).
    pub asset: String,
    /// Tag de la release (ex. « 2025.01.01 »).
    pub release: String,
}

/// Télécharge la dernière release de yt-dlp dans `<data_dir>/bin/`.
pub fn install(data_dir: &Path) -> Result<YtdlpInstall> {
    let os = std::env::consts::OS;
    let arch = std::env::consts::ARCH;
    let asset = asset_for_platform(os, arch).context(format!(
        "pas d'asset yt-dlp précompilé pour {os}/{arch} — installez-le manuellement \
         (https://github.com/yt-dlp/yt-dlp#installation)"
    ))?;
    let client = reqwest::blocking::Client::builder()
        .user_agent(UA)
        .timeout(Duration::from_secs(120))
        .build()
        .context("création du client HTTP")?;

    // Dernière release via l'API GitHub (résout le tag + l'URL de l'asset).
    let rel: serde_json::Value = client
        .get(RELEASE_API)
        .send()
        .context("requête API GitHub")?
        .error_for_status()
        .context("API GitHub en erreur")?
        .json()
        .context("lecture de la release")?;
    let tag = rel["tag_name"].as_str().unwrap_or("").to_string();
    let url = rel["assets"]
        .as_array()
        .and_then(|a| a.iter().find(|x| x["name"].as_str() == Some(asset)))
        .and_then(|x| x["browser_download_url"].as_str())
        .context(format!("asset {asset} introuvable dans la release {tag}"))?
        .to_string();

    let bytes = client
        .get(&url)
        .send()
        .context("téléchargement de l'asset")?
        .error_for_status()
        .context("téléchargement en erreur")?
        .bytes()
        .context("lecture du binaire")?;

    // Écriture atomique : fichier temporaire puis renommage.
    let bin_dir = data_dir.join("bin");
    std::fs::create_dir_all(&bin_dir).context("création de <data_dir>/bin")?;
    let name = bin_name(os);
    let tmp = bin_dir.join(format!(".{name}.tmp"));
    let dst = bin_dir.join(name);
    std::fs::write(&tmp, &bytes).context("écriture du binaire")?;
    std::fs::rename(&tmp, &dst).context("remplacement du binaire")?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(&dst, std::fs::Permissions::from_mode(0o755))
            .context("chmod +x")?;
    }

    let version = probe_version(&dst);
    tracing::info!("yt-dlp {tag} installé dans {}", dst.display());
    Ok(YtdlpInstall {
        installed: version.is_some(),
        version,
        path: dst.display().to_string(),
        asset: asset.to_string(),
        release: tag,
    })
}

pub async fn get_status(State(s): State<AppState>) -> Json<YtdlpStatus> {
    let dd = s.data_dir.clone();
    let res = tokio::task::spawn_blocking(move || status(&dd)).await;
    Json(res.unwrap_or_else(|_| status(&s.data_dir)))
}

pub async fn post_install(State(s): State<AppState>) -> Json<serde_json::Value> {
    let dd = s.data_dir.clone();
    let res = tokio::task::spawn_blocking(move || install(&dd)).await;
    match res {
        Ok(Ok(i)) => Json(serde_json::to_value(i).unwrap_or_default()),
        Ok(Err(e)) => Json(serde_json::json!({ "installed": false, "error": format!("{e:#}") })),
        Err(e) => Json(serde_json::json!({ "installed": false, "error": e.to_string() })),
    }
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
        // Sans AURIS_YTDLP et sans binaire géré, "yt-dlp" du PATH peut exister
        // sur la machine de CI : on vérifie juste la cohérence du contrat.
        let st = status(Path::new("/tmp/auris-inexistant-zzz"));
        assert_eq!(
            st.source == "data",
            st.path.contains("auris-inexistant-zzz")
        );
        assert_eq!(st.installed, st.version.is_some());
    }
}
