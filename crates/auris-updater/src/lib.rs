//! Mise a jour automatique du binaire depuis les releases GitHub (mjcc30/auris).
//!
//! - `check()` interroge l'API GitHub sans rien installer.
//! - `update()` telecharge et remplace le binaire courant.
//! - `spawn_background_check()` verifie toutes les 6 h si active.
//! - Deux canaux (#201) : `stable` (tags `v*`, semver) et `nightly`
//!   (release roulante prerelease `nightly`, comparaison par date de publication
//!   contre le build courant).

use std::sync::{Arc, Mutex, RwLock};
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
}

/// How to restart after an update: privileged helper (system install,
/// #309/#422) or re-exec self (user install, cross-platform, #422).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RestartMode {
    Helper,
    SelfExec,
}

/// Parse une date ISO 8601 / RFC 3339 (ex. « 2026-12-01T04:00:00Z ») en timestamp Unix.
fn parse_iso8601(s: &str) -> Option<i64> {
    chrono::DateTime::parse_from_rfc3339(s)
        .ok()
        .map(|d| d.timestamp())
}

impl Updater {
    pub fn new(config: UpdaterConfig) -> Self {
        let channel = RwLock::new(config.channel);
        Updater {
            config,
            last_check: Arc::new(Mutex::new(None)),
            channel,
        }
    }

    /// Active update channel.
    pub fn channel(&self) -> UpdateChannel {
        *self.channel.read().unwrap()
    }

    /// Sets the channel at runtime and clears the last check (#309).
    pub fn set_channel(&self, ch: UpdateChannel) {
        *self.channel.write().unwrap() = ch;
        *self.last_check.lock().unwrap() = None;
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
        let url = if tag == "latest" {
            format!(
                "https://api.github.com/repos/{}/{}/releases/latest",
                self.config.repo_owner, self.config.repo_name
            )
        } else {
            format!(
                "https://api.github.com/repos/{}/{}/releases/tags/{tag}",
                self.config.repo_owner, self.config.repo_name
            )
        };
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

    /// sha256 attendu pour `asset_name` dans un fichier `checksums-<target>.txt`
    /// (format sha256sum : `<hex>  <fichier>` par ligne). Pure, unit-testee (#425).
    pub fn checksum_for(checksums_text: &str, asset_name: &str) -> Option<String> {
        checksums_text.lines().find_map(|l| {
            let mut it = l.split_whitespace();
            let hex = it.next()?;
            let name = it.next()?;
            if name == asset_name && hex.len() == 64 && hex.chars().all(|c| c.is_ascii_hexdigit()) {
                Some(hex.to_ascii_lowercase())
            } else {
                None
            }
        })
    }

    /// Verifie le sha256 de `bytes` contre la somme hex attendue. Pure (#425).
    pub fn verify_sha256(bytes: &[u8], expected_hex: &str) -> bool {
        use sha2::Digest;
        format!("{:x}", sha2::Sha256::digest(bytes)).eq_ignore_ascii_case(expected_hex)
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

    fn nightly_published_unix(rel: &serde_json::Value) -> i64 {
        rel["published_at"]
            .as_str()
            .or_else(|| rel["updated_at"].as_str())
            .and_then(parse_iso8601)
            .unwrap_or(0)
    }

    /// Nightly channel availability (#380): true when the rolling release was
    /// published after the current build, OR when the label's commit sha8
    /// (`nightly-<sha8>`) differs from the current binary's git sha (a `-dirty`
    /// suffix is ignored). Pure function so it can be unit-tested without network.
    pub fn nightly_update_available(
        published_unix: i64,
        build_unix: i64,
        label: &str,
        current_git: &str,
    ) -> bool {
        if published_unix > 0 && published_unix > build_unix {
            return true;
        }
        let label_sha = label
            .strip_prefix("nightly-")
            .map(|s| s.get(..8).unwrap_or(s));
        let cur_raw = current_git.split('-').next().unwrap_or("");
        let cur_sha = if cur_raw.is_empty() {
            None
        } else {
            Some(cur_raw)
        };
        match (label_sha, cur_sha) {
            (Some(l), Some(c)) => {
                // `git describe --always` may abbreviate to 7 chars while the
                // label carries 8: compare on the common prefix (#411).
                let n = l.len().min(c.len());
                l[..n] != c[..n]
            }
            _ => false,
        }
    }

    /// Interroge GitHub: une mise a jour est-elle disponible ?
    pub fn check(&self) -> Result<UpdateInfo> {
        let info = match self.channel() {
            UpdateChannel::Stable => self.check_stable()?,
            UpdateChannel::Nightly => self.check_nightly()?,
        };
        *self.last_check.lock().unwrap() = Some(info.clone());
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
        self.last_check.lock().unwrap().clone()
    }

    /// Telecharge et applique la mise a jour (remplace le binaire courant).
    /// Necessite les droits d'ecriture sur le binaire; redemarrage requis ensuite.
    pub fn update(&self) -> Result<UpdateInfo> {
        let info = match self.channel() {
            UpdateChannel::Stable => self.update_stable()?,
            UpdateChannel::Nightly => self.update_nightly()?,
        };
        *self.last_check.lock().unwrap() = Some(info.clone());
        Ok(info)
    }

    fn update_stable(&self) -> Result<UpdateInfo> {
        let rel = self.fetch_release("latest")?;
        let tag = rel["tag_name"].as_str().unwrap_or("latest").to_string();
        self.install_release(&rel, &tag, self.release_page_url())
    }

    /// Canal nightly : installe l'asset de la release `nightly` (#425).
    fn update_nightly(&self) -> Result<UpdateInfo> {
        let rel = self.fetch_release("nightly")?;
        let label = Self::nightly_label(&rel);
        self.install_release(&rel, &label, self.release_tag_url("nightly"))
    }

    /// Telecharge l'asset `auris-<target>.tar.gz` de `rel`, verifie son sha256
    /// contre `checksums-<target>.txt` de la meme release (fail closed, #425 :
    /// en install user il n'y a pas de helper root pour re-verifier), extrait le
    /// binaire et remplace l'exe courant (`.old` conserve, restaure en cas
    /// d'echec de copie).
    fn install_release(
        &self,
        rel: &serde_json::Value,
        latest_version: &str,
        release_url: String,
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
        let checksums = client
            .get(&checksums_url)
            .send()
            .context("telechargement des checksums")?
            .error_for_status()
            .context("telechargement des checksums en erreur")?
            .text()
            .context("lecture des checksums")?;
        let expected = Self::checksum_for(&checksums, &asset_name).with_context(|| {
            format!("pas de somme sha256 pour {asset_name} dans {checksums_name}")
        })?;
        anyhow::ensure!(
            Self::verify_sha256(&bytes, &expected),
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

    /// Privileged helper used when the binary is root-owned (system install, #309).
    pub const SELF_INSTALL_HELPER: &str = "/usr/local/sbin/auris-self-install";

    /// Fixed staging path for the downloaded release archive handed to the
    /// privileged helper. The helper re-verifies the archive sha256 root-side
    /// against the official checksums before installing (#422), so a writable
    /// staging file is safe — but the path must stay fixed: the sudoers rule
    /// only allows the helper with exact args, never caller-chosen paths.
    pub const STAGING_ARCHIVE: &str = "/var/lib/auris/update/auris-nightly.tar.gz";

    /// Staging path, overridable via `AURIS_STAGING_ARCHIVE` (tests).
    fn staging_archive() -> std::path::PathBuf {
        std::env::var("AURIS_STAGING_ARCHIVE")
            .map(std::path::PathBuf::from)
            .unwrap_or_else(|_| std::path::PathBuf::from(Self::STAGING_ARCHIVE))
    }

    /// argv of the privileged install: `sudo -n <helper>` with NO extra args
    /// (#422: the helper reads the fixed staging path and verifies it itself).
    pub fn self_install_argv() -> Vec<String> {
        vec![
            "sudo".to_string(),
            "-n".to_string(),
            Self::SELF_INSTALL_HELPER.to_string(),
        ]
    }

    /// argv of the privileged restart: `sudo -n <helper> --restart` — the only
    /// argument the sudoers rule allows besides none (#422).
    pub fn restart_argv() -> Vec<String> {
        let mut v = Self::self_install_argv();
        v.push("--restart".to_string());
        v
    }

    /// Replaces the current exe with `new_exe` (`.old` backup + copy). On
    /// PermissionDenied (root-owned binary, system install), stages the release
    /// `archive` to the fixed staging path and delegates to the privileged
    /// helper via `sudo -n` (#309, locked down #422: the helper verifies the
    /// sha256 root-side, no caller-chosen paths).
    fn install_binary(new_exe: &std::path::Path, archive: &std::path::Path) -> Result<()> {
        let current = std::env::current_exe().context("current_exe")?;
        let old = current.with_extension("old");
        if old.exists() {
            let _ = std::fs::remove_file(&old);
        }
        if let Err(e) = std::fs::rename(&current, &old) {
            if e.kind() == std::io::ErrorKind::PermissionDenied {
                return Self::self_install(archive);
            }
            return Err(e).context("renommage de l'ancien binaire");
        }
        if let Err(e) = std::fs::copy(new_exe, &current) {
            let _ = std::fs::rename(&old, &current);
            if e.kind() == std::io::ErrorKind::PermissionDenied {
                return Self::self_install(archive);
            }
            return Err(e).context("copie du nouveau binaire");
        }
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            std::fs::set_permissions(&current, std::fs::Permissions::from_mode(0o755))
                .context("chmod +x")?;
        }
        Ok(())
    }

    /// Actionable hint when `sudo -n <helper>` fails because the NOPASSWD sudoers
    /// rule is missing or the helper is not installed (#419). Pure: unit-tested.
    fn sudo_hint(stderr: &str) -> Option<String> {
        let s = stderr.to_lowercase();
        let sudo_blocked = s.contains("password is required")
            || s.contains("no tty present")
            || s.contains("lecture du mot de passe");
        let helper_missing = s.contains("command not found") && s.contains("auris-self-install");
        if sudo_blocked || helper_missing {
            Some(format!(
                "install the sudoers rule \"<user> ALL=(root) NOPASSWD: {h} \"\", {h} --restart\" into /etc/sudoers.d/auris-self-install (exact args only, #422 — a rule without args lets the service user install any file as root; see docs/PACKAGING.md), or run the auris service as root",
                h = Self::SELF_INSTALL_HELPER
            ))
        } else {
            None
        }
    }

    /// Stages the downloaded release `archive` to the fixed staging path, then
    /// runs the privileged helper (`sudo -n <helper>`, no args — #422). The
    /// helper verifies the archive sha256 against the official release
    /// checksums and installs it over the fixed target itself.
    fn self_install(archive: &std::path::Path) -> Result<()> {
        let staging = Self::staging_archive();
        if let Some(dir) = staging.parent() {
            std::fs::create_dir_all(dir).context("creation du dossier de staging")?;
        }
        std::fs::copy(archive, &staging).context("staging de l'archive de mise a jour")?;
        let argv = Self::self_install_argv();
        let out = std::process::Command::new(&argv[0])
            .args(&argv[1..])
            .output()
            .context("lancement du helper privilegie")?;
        anyhow::ensure!(
            out.status.success(),
            "helper privilegie en echec: {}{}",
            String::from_utf8_lossy(&out.stderr).trim(),
            Self::sudo_hint(&String::from_utf8_lossy(&out.stderr))
                .map(|h| format!(" — {h}"))
                .unwrap_or_default()
        );
        tracing::info!("binaire installe via {}", Self::SELF_INSTALL_HELPER);
        Ok(())
    }

    /// Picks the restart strategy: privileged helper (system install,
    /// #309/#422) or re-exec self (user install, cross-platform, #422).
    /// Pure: unit-tested.
    fn restart_mode(helper_exists: bool) -> RestartMode {
        if helper_exists {
            RestartMode::Helper
        } else {
            RestartMode::SelfExec
        }
    }

    /// Tests set this env var so `restart_self` refuses to run: exec-ing the
    /// test binary would loop forever (the re-run binary hits the restart
    /// endpoint again). Never set in production.
    fn self_restart_disabled() -> bool {
        std::env::var_os("AURIS_NO_SELF_RESTART").is_some()
    }

    /// Re-execs the current binary with the same arguments (Unix, keeps the
    /// PID — systemd/user-service sees nothing) or spawns it and exits
    /// (Windows). Cross-platform restart for user installs where no service
    /// manager is involved (#422).
    #[cfg(unix)]
    pub fn restart_self() -> Result<()> {
        if Self::self_restart_disabled() {
            anyhow::bail!("self-restart disabled via AURIS_NO_SELF_RESTART");
        }
        use std::os::unix::process::CommandExt;
        let exe = std::env::current_exe().context("current_exe")?;
        let args: Vec<String> = std::env::args().skip(1).collect();
        tracing::info!("re-exec self: {} {:?}", exe.display(), args);
        // exec() only returns on error.
        Err(std::process::Command::new(exe).args(&args).exec()).context("re-exec self")
    }

    /// Windows variant of [`Self::restart_self`]: spawn the new binary, then exit.
    #[cfg(windows)]
    pub fn restart_self() -> Result<()> {
        if Self::self_restart_disabled() {
            anyhow::bail!("self-restart disabled via AURIS_NO_SELF_RESTART");
        }
        let exe = std::env::current_exe().context("current_exe")?;
        let args: Vec<String> = std::env::args().skip(1).collect();
        tracing::info!("spawn self: {} {:?}", exe.display(), args);
        std::process::Command::new(exe)
            .args(&args)
            .spawn()
            .context("spawn self")?;
        std::process::exit(0)
    }

    /// Removes the `.old` backup next to `exe`. Returns true when a file was
    /// removed. Pure core of [`Self::cleanup_old_binary`], unit-tested.
    pub fn cleanup_old_binary_at(exe: &std::path::Path) -> bool {
        let old = exe.with_extension("old");
        if old.exists() {
            match std::fs::remove_file(&old) {
                Ok(()) => return true,
                Err(e) => tracing::warn!("cleanup .old {}: {e}", old.display()),
            }
        }
        false
    }

    /// Drops the `.old` backup of the current binary at startup: if we are
    /// running, the last self-update succeeded (#422).
    pub fn cleanup_old_binary() -> bool {
        match std::env::current_exe() {
            Ok(exe) => Self::cleanup_old_binary_at(&exe),
            Err(_) => false,
        }
    }

    /// Restarts after an update (#309/#422): via the privileged helper when
    /// installed (system install), else re-exec self — cross-platform, works
    /// for user installs on Linux/Windows/macOS without any service manager.
    pub fn restart_service(&self) -> Result<String> {
        let service = self.config.bin_name.clone();
        match Self::restart_mode(std::path::Path::new(Self::SELF_INSTALL_HELPER).exists()) {
            RestartMode::Helper => {
                let argv = Self::restart_argv();
                let out = std::process::Command::new(&argv[0])
                    .args(&argv[1..])
                    .output()
                    .context("lancement du helper privilegie")?;
                anyhow::ensure!(
                    out.status.success(),
                    "redemarrage en echec: {}{}",
                    String::from_utf8_lossy(&out.stderr).trim(),
                    Self::sudo_hint(&String::from_utf8_lossy(&out.stderr))
                        .map(|h| format!(" — {h}"))
                        .unwrap_or_default()
                );
                Ok(format!("service {service} redemarre"))
            }
            RestartMode::SelfExec => {
                Self::restart_self().context("redemarrage (re-exec)")?;
                Ok(format!("processus {service} redemarre (re-exec)"))
            }
        }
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
    fn sudo_hint_password_required_419() {
        // #419: sudo -n without a NOPASSWD sudoers rule -> actionable hint
        let h = Updater::sudo_hint("sudo: a password is required").unwrap();
        assert!(h.contains("NOPASSWD"), "{h}");
        assert!(h.contains(Updater::SELF_INSTALL_HELPER), "{h}");
        assert!(h.contains("/etc/sudoers.d/"), "{h}");
        // #422: the rule must pin the exact args ("" and --restart), otherwise
        // the helper accepts user-controlled paths = root privesc.
        assert!(h.contains("--restart"), "{h}");
        let h =
            Updater::sudo_hint("sudo: no tty present and no askpass program specified").unwrap();
        assert!(h.contains("NOPASSWD"), "{h}");
    }

    #[test]
    fn sudo_hint_helper_missing_419() {
        // helper not installed: sudo reports "command not found"
        let h = Updater::sudo_hint("sudo: /usr/local/sbin/auris-self-install: command not found")
            .unwrap();
        assert!(h.contains("auris-self-install"), "{h}");
        assert!(h.contains("PACKAGING"), "{h}");
    }

    #[test]
    fn sudo_hint_other_errors_untouched() {
        assert!(Updater::sudo_hint("helper privilegie en echec: permission denied").is_none());
        assert!(Updater::sudo_hint("").is_none());
    }

    #[test]
    fn restart_mode_helper_vs_self_exec_422() {
        assert_eq!(Updater::restart_mode(true), RestartMode::Helper);
        assert_eq!(Updater::restart_mode(false), RestartMode::SelfExec);
    }

    #[test]
    fn restart_self_refuses_when_env_guard_set_422() {
        // Safety: test-only env var, unique to this test; no other test
        // reads it and the process is single-purpose (test binary).
        unsafe { std::env::set_var("AURIS_NO_SELF_RESTART", "1") };
        assert!(Updater::restart_self().is_err());
        unsafe { std::env::remove_var("AURIS_NO_SELF_RESTART") };
    }

    #[test]
    fn checksum_for_parse_sha256sum_format_425() {
        let hex = "ab".repeat(32);
        let txt = format!(
            "{hex}  auris-x86_64-unknown-linux-gnu.tar.gz\n{hex}  checksums-x86_64-unknown-linux-gnu.txt\n"
        );
        assert_eq!(
            Updater::checksum_for(&txt, "auris-x86_64-unknown-linux-gnu.tar.gz"),
            Some(hex.clone()),
        );
        assert_eq!(Updater::checksum_for(&txt, "absent.tar.gz"), None);
        // ligne mal formee (hex invalide) -> None
        assert_eq!(
            Updater::checksum_for("zz  auris.tar.gz", "auris.tar.gz"),
            None
        );
    }

    #[test]
    fn verify_sha256_ok_et_ko_425() {
        // sha256 connu de b"hello"
        let hello = "2cf24dba5fb0a30e26e83b2ac5b9e29e1b161e5c1fa7425e73043362938b9824";
        assert!(Updater::verify_sha256(b"hello", hello));
        assert!(Updater::verify_sha256(b"hello", &hello.to_uppercase()));
        assert!(!Updater::verify_sha256(b"hello", &"0".repeat(64)));
    }

    #[test]
    fn cleanup_old_binary_removes_backup_422() {
        let dir = std::env::temp_dir().join(format!("auris-cleanup-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let exe = dir.join("auris");
        let old = dir.join("auris.old");
        std::fs::write(&exe, b"new").unwrap();
        std::fs::write(&old, b"old").unwrap();
        assert!(Updater::cleanup_old_binary_at(&exe));
        assert!(!old.exists());
        assert!(exe.exists());
        // Second call: nothing left to remove.
        assert!(!Updater::cleanup_old_binary_at(&exe));
        let _ = std::fs::remove_dir_all(&dir);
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
    fn nightly_update_available_common_prefix_411() {
        // Label carries sha8 (8 chars) but `git describe --always` embeds a
        // 7-char sha in the binary: same commit must mean "no update" (#411).
        assert!(!Updater::nightly_update_available(
            0,
            0,
            "nightly-32e9e045",
            "32e9e04"
        ));
        assert!(!Updater::nightly_update_available(
            0,
            0,
            "nightly-32e9e045",
            "32e9e04-dirty"
        ));
        // Different commit -> update available.
        assert!(Updater::nightly_update_available(
            0,
            0,
            "nightly-25c7533f",
            "32e9e04"
        ));
        // Published after the current build -> update regardless of the sha.
        assert!(Updater::nightly_update_available(
            2_000_000_000,
            1_000_000_000,
            "nightly-32e9e045",
            "32e9e04"
        ));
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
