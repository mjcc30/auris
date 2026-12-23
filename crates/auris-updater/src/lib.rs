//! Mise a jour automatique du binaire depuis les releases GitHub (mjcc30/auris).
//!
//! - `check()` interroge l'API GitHub sans rien installer.
//! - `update()` telecharge et remplace le binaire courant.
//! - `spawn_background_check()` verifie toutes les 6 h si active.
//! - Deux canaux (#201) : `stable` (tags `v*`, semver) et `nightly`
//!   (release roulante prerelease `nightly`, comparaison par date de publication
//!   contre le build courant).

mod image;
mod install;
mod nightly;
mod verify;

pub use install::RestartMode;

use std::sync::{Arc, Mutex, RwLock};
use std::time::Duration;

use anyhow::{Context, Result};
use auris_core::{MutexExt, RwLockExt, UpdateInfo};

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
    /// Git describe of the current binary (AURIS_GIT_DESCRIBE, may end in
    /// `-dirty`) — nightly commit-sha comparison (#380).
    pub current_git: String,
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
            current_git: String::new(),
        }
    }
}

pub struct Updater {
    pub config: UpdaterConfig,
    /// Dernier resultat de verification partage avec l'API.
    pub last_check: Arc<Mutex<Option<UpdateInfo>>>,
    /// Active channel, changeable at runtime from the UI (#309).
    channel: RwLock<UpdateChannel>,
    /// Run just before a restart, which skips any orderly shutdown (#837).
    before_restart: std::sync::OnceLock<Box<dyn Fn() + Send + Sync>>,
    /// Run from the container image (#952), see `image`.
    from_image: bool,
    /// GitHub API root, replaced by tests.
    api_base: String,
}

impl Updater {
    pub fn new(config: UpdaterConfig) -> Self {
        let channel = RwLock::new(config.channel);
        // Capture the binary path before any install renames it.
        let _ = install::exe_path();
        Updater {
            config,
            last_check: Arc::new(Mutex::new(None)),
            channel,
            before_restart: std::sync::OnceLock::new(),
            from_image: image::from_env(),
            api_base: "https://api.github.com".into(),
        }
    }

    /// Active update channel: an image only follows stable releases (#952).
    pub fn channel(&self) -> UpdateChannel {
        if self.from_image {
            return UpdateChannel::Stable;
        }
        *self.channel.read_or_recover()
    }

    /// Sets the channel at runtime and clears the last check (#309).
    pub fn set_channel(&self, ch: UpdateChannel) {
        *self.channel.write_or_recover() = ch;
        *self.last_check.lock_or_recover() = None;
    }

    /// Check that never fails: an error becomes a well-formed `UpdateInfo`
    /// with the `error` field set (#309), so the API/UI never sees a bare
    /// `{ "error": ... }` object (rendered as "vundefined" before).
    pub fn check_lenient(&self) -> UpdateInfo {
        match self.check() {
            Ok(i) => i,
            Err(e) => UpdateInfo::errored(
                self.config.current_version.clone(),
                self.channel().as_str(),
                format!("{e:#}"),
            ),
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

    fn http_client(&self, timeout: Duration) -> Result<reqwest::blocking::Client> {
        Ok(reqwest::blocking::Client::builder()
            .user_agent(concat!("auris/", env!("CARGO_PKG_VERSION")))
            .timeout(timeout)
            .build()?)
    }

    /// Release GitHub via l'API : `tag` = nom de tag ("nightly") ou "latest"
    /// (derniere release stable `v*`). Remplace self_update (#425 : sa pile
    /// reqwest 0.13 tirait aws-lc-rs/fs_extra, Scorecard 2.9).
    fn fetch_release(&self, tag: &str) -> Result<serde_json::Value> {
        let path = if tag == "latest" {
            tag.to_string()
        } else {
            format!("tags/{tag}")
        };
        let url = format!(
            "{}/repos/{}/{}/releases/{path}",
            self.api_base, self.config.repo_owner, self.config.repo_name
        );
        let rel: serde_json::Value = self
            .http_client(Duration::from_secs(30))?
            .get(&url)
            .send()
            .context(format!("requete API GitHub (release {tag})"))?
            .error_for_status()
            .context(format!("release {tag} en erreur"))?
            .json()
            .context(format!("lecture de la release {tag}"))?;
        Ok(rel)
    }

    /// Changelog of a release (#380): the release body without the
    /// `commit: <sha>` line used by nightly labels; None when empty.
    /// Pure function so it can be unit-tested without network.
    pub fn release_notes(body: Option<&str>) -> Option<String> {
        let cleaned = body
            .unwrap_or("")
            .lines()
            .filter(|l| !l.trim_start().starts_with("commit:"))
            .collect::<Vec<_>>()
            .join(
                "
",
            )
            .trim()
            .to_string();
        if cleaned.is_empty() {
            None
        } else {
            Some(cleaned)
        }
    }

    /// Publication date of a release, ISO 8601 as returned by the GitHub API
    /// (`published_at`, fallback `created_at`); None when absent. Pure so it
    /// can be unit-tested without network (#496).
    pub fn release_published_at(rel: &serde_json::Value) -> Option<String> {
        rel["published_at"]
            .as_str()
            .or_else(|| rel["created_at"].as_str())
            .map(str::to_string)
    }

    /// Interroge GitHub: une mise a jour est-elle disponible ?
    pub fn check(&self) -> Result<UpdateInfo> {
        let info = match self.channel() {
            UpdateChannel::Stable if self.from_image => self.check_image()?,
            UpdateChannel::Stable => self.check_stable()?,
            UpdateChannel::Nightly => self.check_nightly()?,
        };
        *self.last_check.lock_or_recover() = Some(info.clone());
        Ok(info)
    }

    /// Canal stable : derniere release `v*` (semver) via l'API GitHub (#425).
    fn check_stable(&self) -> Result<UpdateInfo> {
        let rel = self.fetch_release("latest")?;
        let latest_version = rel["tag_name"].as_str().unwrap_or_default().to_string();
        let notes = Self::release_notes(rel["body"].as_str());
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
            channel: self.channel().as_str().to_string(),
            error: None,
            notes,
            published_at: Self::release_published_at(&rel),
        })
    }

    /// Canal nightly (#201) : dispo si la release `nightly` a ete publiee apres le
    /// build courant, ou si son commit (sha8 du label) differe du binaire courant
    /// (#380: a local "dirty" build newer than the published release must still
    /// offer the update).
    fn check_nightly(&self) -> Result<UpdateInfo> {
        let rel = self.fetch_release("nightly")?;
        let published_unix = Self::nightly_published_unix(&rel);
        let label = Self::nightly_label(&rel);
        let available = Self::nightly_update_available(
            published_unix,
            self.config.build_unix,
            &label,
            &self.config.current_git,
        );
        Ok(UpdateInfo {
            current_version: self.config.current_version.clone(),
            latest_version: label,
            update_available: available,
            release_url: Some(self.release_tag_url("nightly")),
            checked_at: chrono::Utc::now().timestamp(),
            channel: self.channel().as_str().to_string(),
            error: None,
            notes: Self::release_notes(rel["body"].as_str()),
            published_at: Self::release_published_at(&rel),
        })
    }

    pub fn last_check(&self) -> Option<UpdateInfo> {
        self.last_check.lock_or_recover().clone()
    }

    /// Telecharge et applique la mise a jour (remplace le binaire courant).
    /// Necessite les droits d'ecriture sur le binaire; redemarrage requis ensuite.
    pub fn update(&self) -> Result<UpdateInfo> {
        self.ensure_self_update()?;
        let info = match self.channel() {
            UpdateChannel::Stable => self.update_stable()?,
            UpdateChannel::Nightly => self.update_nightly()?,
        };
        *self.last_check.lock_or_recover() = Some(info.clone());
        Ok(info)
    }

    fn update_stable(&self) -> Result<UpdateInfo> {
        let rel = self.fetch_release("latest")?;
        let tag = rel["tag_name"].as_str().unwrap_or("latest").to_string();
        // shortcut: stable releases are not signed yet (release.yml), sha256 only;
        // pass a key here once release.yml publishes `.minisig` files.
        self.install_release(&rel, &tag, self.release_page_url(), None)
    }

    /// Nightly channel: installs the asset of the rolling nightly release (#425),
    /// minisign-signed (#530).
    fn update_nightly(&self) -> Result<UpdateInfo> {
        let rel = self.fetch_release("nightly")?;
        let label = Self::nightly_label(&rel);
        self.install_release(
            &rel,
            &label,
            self.release_tag_url("nightly"),
            Some(verify::NIGHTLY_MINISIGN_PUBLIC_KEY),
        )
    }

    /// Telecharge l'asset `auris-<target>.tar.gz` de `rel`, verifie son sha256
    /// contre `checksums-<target>.txt` de la meme release (fail closed, #425 :
    /// en install user il n'y a pas de helper root pour re-verifier), extrait le
    /// binaire et remplace l'exe courant (`.old` conserve, restaure en cas
    /// d'echec de copie). With `minisign_key`, the `<asset>.minisig` signature
    /// is mandatory and verified first (#530).
    fn install_release(
        &self,
        rel: &serde_json::Value,
        latest_version: &str,
        release_url: String,
        minisign_key: Option<&str>,
    ) -> Result<UpdateInfo> {
        let target = Self::target();
        let asset_name = format!("auris-{target}.tar.gz");
        let find_asset = |name: &str| {
            rel["assets"].as_array().and_then(|a| {
                a.iter()
                    .find(|x| x["name"].as_str() == Some(name))
                    .and_then(|x| x["browser_download_url"].as_str())
                    .map(str::to_string)
            })
        };
        let asset_url = find_asset(&asset_name)
            .with_context(|| format!("asset {asset_name} introuvable dans la release"))?;
        let checksums_name = format!("checksums-{target}.txt");
        let checksums_url = find_asset(&checksums_name)
            .with_context(|| format!("asset {checksums_name} introuvable dans la release"))?;
        let client = self.http_client(Duration::from_secs(300))?;
        let bytes = client
            .get(&asset_url)
            .send()
            .context("telechargement de l'archive")?
            .error_for_status()
            .context("telechargement de l'archive en erreur")?
            .bytes()
            .context("lecture de l'archive")?;
        let get_text = |url: &str, what: &str| -> Result<String> {
            client
                .get(url)
                .send()
                .with_context(|| format!("telechargement {what}"))?
                .error_for_status()
                .with_context(|| format!("telechargement {what} en erreur"))?
                .text()
                .with_context(|| format!("lecture {what}"))
        };
        // #530: a signed channel refuses the asset unless its `.minisig` verifies,
        // before anything is written to disk; sha256 below is no fallback.
        if let Some(key) = minisign_key {
            let sig = match find_asset(&format!("{asset_name}.minisig")) {
                Some(url) => Some(get_text(&url, "de la signature minisign")?),
                None => None,
            };
            Self::verify_minisign(&bytes, sig.as_deref(), key, &asset_name)?;
        }
        let checksums = get_text(&checksums_url, "des checksums")?;
        let expected = Self::checksum_for(&checksums, &asset_name).with_context(|| {
            format!("pas de somme sha256 pour {asset_name} dans {checksums_name}")
        })?;
        anyhow::ensure!(
            auris_core::verify_sha256(&bytes, &expected).is_ok(),
            "sha256 de {asset_name} invalide (attendu {expected})"
        );

        // Extraction dans un dossier temporaire.
        let tmp = std::env::temp_dir().join(format!("auris-update-{}", std::process::id()));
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

        // Replace the current exe (privileged helper when root-owned, #309/#422).
        Self::install_binary(&new_exe, &archive).context("installation du nouveau binaire")?;
        let _ = std::fs::remove_dir_all(&tmp);

        tracing::info!("mise a jour appliquee: {latest_version}");
        Ok(UpdateInfo {
            current_version: self.config.current_version.clone(),
            latest_version: latest_version.to_string(),
            update_available: false,
            release_url: Some(release_url),
            checked_at: chrono::Utc::now().timestamp(),
            channel: self.channel().as_str().to_string(),
            error: None,
            notes: None,
            published_at: Self::release_published_at(rel),
        })
    }

    /// Verifie en arriere-plan toutes les 6 h (si auto_check).
    pub fn spawn_background_check(self: &Arc<Self>) {
        // #422: we are running, so the last self-update succeeded — drop the
        // previous binary backup next to the executable (cross-platform).
        Self::cleanup_old_binary();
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
    fn release_published_at_496() {
        // #496: ISO 8601 de l'API GitHub, `published_at` prioritaire sur `created_at`
        let rel = serde_json::json!({
            "published_at": "2026-12-12T10:00:00Z",
            "created_at": "2026-12-11T09:00:00Z"
        });
        assert_eq!(
            Updater::release_published_at(&rel).as_deref(),
            Some("2026-12-12T10:00:00Z")
        );
        let rel = serde_json::json!({ "created_at": "2026-12-11T09:00:00Z" });
        assert_eq!(
            Updater::release_published_at(&rel).as_deref(),
            Some("2026-12-11T09:00:00Z")
        );
        assert_eq!(Updater::release_published_at(&serde_json::json!({})), None);
    }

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
    fn updater_still_answers_after_a_panic_in_a_lock_holder_615() {
        let u = Updater::new(UpdaterConfig::default());
        std::thread::scope(|s| {
            let holder = s.spawn(|| {
                let _channel = u.channel.write().unwrap();
                let _last = u.last_check.lock().unwrap();
                panic!("simulated poison");
            });
            assert!(holder.join().is_err());
        });
        assert_eq!(u.channel(), UpdateChannel::Nightly);
        u.set_channel(UpdateChannel::Stable);
        assert_eq!(u.channel(), UpdateChannel::Stable);
    }
}
