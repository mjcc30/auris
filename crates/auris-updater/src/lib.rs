//! Mise a jour automatique du binaire depuis les releases GitHub (mjcc30/auris).
//!
//! - `check()` interroge l'API GitHub sans rien installer.
//! - `update()` telecharge et remplace le binaire courant.
//! - `spawn_background_check()` verifie toutes les 6 h si active.
//! - Deux canaux (#201) : `stable` (tags `v*`, semver via self_update) et `nightly`
//!   (release roulante prerelease `nightly`, comparaison par date de publication
//!   contre le build courant).

use std::sync::{Arc, Mutex};
use std::time::Duration;

use anyhow::{Context, Result};
use auris_core::UpdateInfo;

/// Canal de mise a jour (#201).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum UpdateChannel {
    /// Stable channel: `v*` tags (official release) — semver comparison.
    Stable,
    /// Nightly channel: rolling `nightly` prerelease — date comparison.
    Nightly,
}

impl UpdateChannel {
    pub fn as_str(&self) -> &'static str {
        match self {
            UpdateChannel::Stable => "stable",
            UpdateChannel::Nightly => "nightly",
        }
    }

    pub fn parse(s: &str) -> Self {
        match s.trim().to_ascii_lowercase().as_str() {
            "stable" => UpdateChannel::Stable,
            _ => UpdateChannel::Nightly,
        }
    }
}

/// Configuration du depot de releases.
pub struct UpdaterConfig {
    pub repo_owner: String,
    pub repo_name: String,
    pub bin_name: String,
    pub current_version: String,
    /// Active la verification periodique en arriere-plan.
    pub auto_check: bool,
    /// Update channel (#201): nightly (default, rolling prerelease) or stable (v* tags).
    pub channel: UpdateChannel,
    /// Build Unix (secondes) du binaire courant — comparaison du canal nightly.
    pub build_unix: i64,
}

impl Default for UpdaterConfig {
    fn default() -> Self {
        UpdaterConfig {
            repo_owner: "mjcc30".into(),
            repo_name: "auris".into(),
            bin_name: "auris".into(),
            current_version: env!("CARGO_PKG_VERSION").into(),
            auto_check: true,
            channel: UpdateChannel::Nightly,
            build_unix: 0,
        }
    }
}

pub struct Updater {
    pub config: UpdaterConfig,
    /// Dernier resultat de verification partage avec l'API.
    pub last_check: Arc<Mutex<Option<UpdateInfo>>>,
}

/// Parse une date ISO 8601 / RFC 3339 (ex. « 2026-12-01T04:00:00Z ») en timestamp Unix.
fn parse_iso8601(s: &str) -> Option<i64> {
    chrono::DateTime::parse_from_rfc3339(s)
        .ok()
        .map(|d| d.timestamp())
}

impl Updater {
    pub fn new(config: UpdaterConfig) -> Self {
        Updater {
            config,
            last_check: Arc::new(Mutex::new(None)),
        }
    }

    fn target() -> String {
        let arch = std::env::consts::ARCH;
        let os = match std::env::consts::OS {
            "linux" => "unknown-linux-gnu",
            "macos" => "apple-darwin",
            "windows" => "pc-windows-msvc",
            other => other,
        };
        format!("{arch}-{os}")
    }

    fn release_page_url(&self) -> String {
        format!(
            "https://github.com/{}/{}/releases/latest",
            self.config.repo_owner, self.config.repo_name
        )
    }

    fn release_tag_url(&self, tag: &str) -> String {
        format!(
            "https://github.com/{}/{}/releases/tag/{tag}",
            self.config.repo_owner, self.config.repo_name
        )
    }

    fn make_update(&self) -> Result<self_update::backends::github::Update> {
        Ok(self_update::backends::github::Update::configure()
            .repo_owner(&self.config.repo_owner)
            .repo_name(&self.config.repo_name)
            .bin_name(&self.config.bin_name)
            .current_version(&self.config.current_version)
            .target(Self::target())
            .build()?)
    }

    fn http_client(&self, timeout: Duration) -> Result<reqwest::blocking::Client> {
        Ok(reqwest::blocking::Client::builder()
            .user_agent(concat!("auris/", env!("CARGO_PKG_VERSION")))
            .timeout(timeout)
            .build()?)
    }

    /// Release roulante `nightly` (prerelease) via l'API GitHub.
    fn fetch_nightly_release(&self) -> Result<serde_json::Value> {
        let url = format!(
            "https://api.github.com/repos/{}/{}/releases/tags/nightly",
            self.config.repo_owner, self.config.repo_name
        );
        let rel: serde_json::Value = self
            .http_client(Duration::from_secs(30))?
            .get(&url)
            .send()
            .context("requete API GitHub (nightly)")?
            .error_for_status()
            .context("release nightly en erreur")?
            .json()
            .context("lecture de la release nightly")?;
        Ok(rel)
    }

    /// Label `nightly-<sha8>` from the release body (`commit: <sha>`).
    fn nightly_label(rel: &serde_json::Value) -> String {
        let sha = rel["body"]
            .as_str()
            .and_then(|b| b.lines().find_map(|l| l.strip_prefix("commit: ")))
            .unwrap_or("")
            .trim();
        if sha.len() >= 8 {
            format!("nightly-{}", &sha[..8])
        } else {
            rel["tag_name"].as_str().unwrap_or("nightly").to_string()
        }
    }

    fn nightly_published_unix(rel: &serde_json::Value) -> i64 {
        rel["published_at"]
            .as_str()
            .or_else(|| rel["updated_at"].as_str())
            .and_then(parse_iso8601)
            .unwrap_or(0)
    }

    /// Interroge GitHub: une mise a jour est-elle disponible ?
    pub fn check(&self) -> Result<UpdateInfo> {
        let info = match self.config.channel {
            UpdateChannel::Stable => self.check_stable()?,
            UpdateChannel::Nightly => self.check_nightly()?,
        };
        *self.last_check.lock().unwrap() = Some(info.clone());
        Ok(info)
    }

    /// Canal stable : derniere release `v*` (semver) via self_update.
    fn check_stable(&self) -> Result<UpdateInfo> {
        let upd = self.make_update()?;
        let latest = upd.get_latest_release()?;
        let latest_version = latest
            .latest()
            .map(|r| r.version().to_string())
            .unwrap_or_default();
        let cur = self.config.current_version.clone();
        let available = semver::Version::parse(latest_version.trim_start_matches('v'))
            .ok()
            .zip(semver::Version::parse(cur.trim_start_matches('v')).ok())
            .map(|(l, c)| l > c)
            .unwrap_or(false);
        Ok(UpdateInfo {
            current_version: cur,
            latest_version,
            update_available: available,
            release_url: Some(self.release_page_url()),
            checked_at: chrono::Utc::now().timestamp(),
            channel: self.config.channel.as_str().to_string(),
        })
    }

    /// Canal nightly (#201) : dispo si la release `nightly` a ete publiee apres le
    /// build courant (le tag roulant n'est pas comparable en semver).
    fn check_nightly(&self) -> Result<UpdateInfo> {
        let rel = self.fetch_nightly_release()?;
        let published_unix = Self::nightly_published_unix(&rel);
        let available = published_unix > 0 && published_unix > self.config.build_unix;
        Ok(UpdateInfo {
            current_version: self.config.current_version.clone(),
            latest_version: Self::nightly_label(&rel),
            update_available: available,
            release_url: Some(self.release_tag_url("nightly")),
            checked_at: chrono::Utc::now().timestamp(),
            channel: self.config.channel.as_str().to_string(),
        })
    }

    pub fn last_check(&self) -> Option<UpdateInfo> {
        self.last_check.lock().unwrap().clone()
    }

    /// Telecharge et applique la mise a jour (remplace le binaire courant).
    /// Necessite les droits d'ecriture sur le binaire; redemarrage requis ensuite.
    pub fn update(&self) -> Result<UpdateInfo> {
        let info = match self.config.channel {
            UpdateChannel::Stable => self.update_stable()?,
            UpdateChannel::Nightly => self.update_nightly()?,
        };
        *self.last_check.lock().unwrap() = Some(info.clone());
        Ok(info)
    }

    fn update_stable(&self) -> Result<UpdateInfo> {
        let upd = self.make_update()?;
        let status = upd.update()?;
        if status.is_updated() {
            tracing::info!("mise a jour appliquee: {}", status.version());
        } else {
            tracing::info!("deja a jour: {}", status.version());
        }
        Ok(UpdateInfo {
            current_version: self.config.current_version.clone(),
            latest_version: status.version().to_string(),
            update_available: false,
            release_url: Some(self.release_page_url()),
            checked_at: chrono::Utc::now().timestamp(),
            channel: self.config.channel.as_str().to_string(),
        })
    }

    /// Canal nightly : telecharge l'asset `auris-<target>.tar.gz` de la release
    /// `nightly`, extrait le binaire et remplace l'exe courant (l'ancien est
    /// conserve a cote en `.old`, restaure en cas d'echec de copie).
    fn update_nightly(&self) -> Result<UpdateInfo> {
        let rel = self.fetch_nightly_release()?;
        let asset_name = format!("auris-{}.tar.gz", Self::target());
        let url = rel["assets"]
            .as_array()
            .and_then(|a| {
                a.iter()
                    .find(|x| x["name"].as_str() == Some(asset_name.as_str()))
            })
            .and_then(|x| x["browser_download_url"].as_str())
            .with_context(|| format!("asset {asset_name} introuvable dans la release nightly"))?
            .to_string();
        let bytes = self
            .http_client(Duration::from_secs(300))?
            .get(&url)
            .send()
            .context("telechargement nightly")?
            .error_for_status()
            .context("telechargement nightly en erreur")?
            .bytes()
            .context("lecture de l'archive nightly")?;

        // Extraction dans un dossier temporaire.
        let tmp = std::env::temp_dir().join(format!("auris-nightly-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&tmp);
        std::fs::create_dir_all(&tmp).context("creation du dossier temporaire")?;
        let archive = tmp.join("asset.tar.gz");
        std::fs::write(&archive, &bytes).context("ecriture de l'archive")?;
        {
            let gz = flate2::read::GzDecoder::new(std::fs::File::open(&archive)?);
            let mut ar = tar::Archive::new(gz);
            ar.unpack(&tmp).context("extraction de l'archive")?;
        }
        let bin_name = if cfg!(windows) { "auris.exe" } else { "auris" };
        let new_exe = tmp.join(bin_name);
        anyhow::ensure!(new_exe.is_file(), "binaire {bin_name} absent de l'archive");

        // Remplacement : renomme l'exe courant en `.old`, copie le nouveau.
        let current = std::env::current_exe().context("current_exe")?;
        let old = current.with_extension("old");
        if old.exists() {
            std::fs::remove_file(&old)?;
        }
        std::fs::rename(&current, &old).context("renommage de l'ancien binaire")?;
        if let Err(e) = std::fs::copy(&new_exe, &current) {
            let _ = std::fs::rename(&old, &current);
            return Err(e).context("copie du nouveau binaire");
        }
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            std::fs::set_permissions(&current, std::fs::Permissions::from_mode(0o755))
                .context("chmod +x")?;
        }
        let _ = std::fs::remove_dir_all(&tmp);

        let label = Self::nightly_label(&rel);
        tracing::info!("nightly appliquee: {label}");
        Ok(UpdateInfo {
            current_version: self.config.current_version.clone(),
            latest_version: label,
            update_available: false,
            release_url: Some(self.release_tag_url("nightly")),
            checked_at: chrono::Utc::now().timestamp(),
            channel: self.config.channel.as_str().to_string(),
        })
    }

    /// Verifie en arriere-plan toutes les 6 h (si auto_check).
    pub fn spawn_background_check(self: &Arc<Self>) {
        if !self.config.auto_check {
            return;
        }
        let updater = self.clone();
        std::thread::spawn(move || {
            loop {
                std::thread::sleep(Duration::from_secs(6 * 3600));
                match updater.check() {
                    Ok(i) if i.update_available => {
                        tracing::info!(
                            "mise a jour disponible: {} -> {}",
                            i.current_version,
                            i.latest_version
                        )
                    }
                    Ok(_) => {}
                    Err(e) => tracing::warn!("check mise a jour: {e}"),
                }
            }
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn channel_parse() {
        assert_eq!(UpdateChannel::parse("nightly"), UpdateChannel::Nightly);
        assert_eq!(UpdateChannel::parse(" Nightly "), UpdateChannel::Nightly);
        assert_eq!(UpdateChannel::parse("stable"), UpdateChannel::Stable);
        assert_eq!(UpdateChannel::parse(""), UpdateChannel::Nightly);
        assert_eq!(UpdateChannel::parse("zzz"), UpdateChannel::Nightly);
        assert_eq!(UpdateChannel::Nightly.as_str(), "nightly");
    }

    #[test]
    fn parse_iso8601_rfc3339() {
        assert!(parse_iso8601("2026-12-01T04:00:00Z").unwrap() > 1_700_000_000);
        assert_eq!(parse_iso8601("pas une date"), None);
    }

    #[test]
    fn nightly_label_avec_sha() {
        let rel = serde_json::json!({"tag_name": "nightly", "body": "build auto\ncommit: 5dcccf0123456789abcdef\n"});
        assert_eq!(Updater::nightly_label(&rel), "nightly-5dcccf01");
    }

    #[test]
    fn nightly_label_sans_sha_retombe_sur_le_tag() {
        let rel = serde_json::json!({"tag_name": "nightly", "body": ""});
        assert_eq!(Updater::nightly_label(&rel), "nightly");
    }

    #[test]
    fn nightly_published_unix() {
        let rel = serde_json::json!({"published_at": "2026-12-01T04:00:00Z"});
        assert!(Updater::nightly_published_unix(&rel) > 1_700_000_000);
        let rel2 = serde_json::json!({"updated_at": "2026-12-02T04:00:00Z"});
        assert!(Updater::nightly_published_unix(&rel2) > 1_700_000_000);
        let rel3 = serde_json::json!({});
        assert_eq!(Updater::nightly_published_unix(&rel3), 0);
    }
}
