//! Binary replacement and restart after an update: user install (rename +
//! copy, re-exec self) or system install (privileged helper via `sudo -n`).

use anyhow::{Context, Result};

use crate::Updater;

/// Path of the binary to replace and restart, read once (at `Updater::new`):
/// on Linux `current_exe()` follows the rename done by an install, so a later
/// read names the `.old` backup, i.e. the previous version.
pub(crate) fn exe_path() -> Result<&'static std::path::Path> {
    static EXE: std::sync::OnceLock<std::path::PathBuf> = std::sync::OnceLock::new();
    if let Some(exe) = EXE.get() {
        return Ok(exe);
    }
    let exe = installed_path(std::env::current_exe().context("current_exe")?);
    Ok(EXE.get_or_init(|| exe))
}

/// Recovers an instance started from the `.old` backup (restarted by code that
/// followed the rename): the installed binary is the sibling without `.old`,
/// when it exists. Otherwise the path is kept (no better target).
fn installed_path(exe: std::path::PathBuf) -> std::path::PathBuf {
    if exe.extension().is_some_and(|e| e == "old") {
        let installed = exe.with_extension("");
        if installed.is_file() {
            return installed;
        }
    }
    exe
}

/// How this install replaces and restarts its program.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum InstallMode {
    /// The folder of the program is writable: rename + copy, then re-exec self
    /// (cross-platform, no service manager needed, #422).
    Direct,
    /// The root helper of a system install (#309/#422).
    Helper,
}

/// A real write: permission bits say nothing of Windows ACLs, read-only mounts
/// or the capabilities of the account.
fn folder_writable(dir: &std::path::Path) -> bool {
    let probe = dir.join(format!(".auris-write-test-{}", std::process::id()));
    let written = std::fs::write(&probe, b"").is_ok();
    let _ = std::fs::remove_file(&probe);
    written
}

/// Asks sudo itself: the helper alone, without sudo or its rule, is no use.
#[cfg(unix)]
fn helper_allowed() -> bool {
    std::path::Path::new(Updater::SELF_INSTALL_HELPER).exists()
        && std::process::Command::new("sudo")
            .args(["-n", "-l", Updater::SELF_INSTALL_HELPER])
            .output()
            .is_ok_and(|out| out.status.success())
}

/// The helper is for Linux services: nothing of it may run on Windows.
#[cfg(not(unix))]
fn helper_allowed() -> bool {
    false
}

impl Updater {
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

    /// Can this install update itself, and how? `None`: only by hand (#984).
    /// Asked at each use: sudo or the package can come later.
    pub(crate) fn install_mode(&self) -> Option<InstallMode> {
        let writable = self.program_dir.as_deref().is_some_and(folder_writable);
        Self::install_mode_for(writable, helper_allowed)
    }

    /// Pure core of [`Self::install_mode`], unit-tested.
    fn install_mode_for(writable: bool, helper_allowed: fn() -> bool) -> Option<InstallMode> {
        if writable {
            Some(InstallMode::Direct)
        } else {
            helper_allowed().then_some(InstallMode::Helper)
        }
    }

    /// Replaces the current exe with `new_exe` (`.old` backup + copy).
    pub(crate) fn install_binary(new_exe: &std::path::Path) -> Result<()> {
        Self::install_at(exe_path()?, new_exe)
    }

    fn install_at(current: &std::path::Path, new_exe: &std::path::Path) -> Result<()> {
        let old = current.with_extension("old");
        // The backup is removed below: it must never be the target itself.
        anyhow::ensure!(
            old != current,
            "{} est une sauvegarde : lancez le binaire auris",
            current.display()
        );
        if old.exists() {
            let _ = std::fs::remove_file(&old);
        }
        std::fs::rename(current, &old).context("renommage de l'ancien binaire")?;
        if let Err(e) = std::fs::copy(new_exe, current) {
            let _ = std::fs::rename(&old, current);
            return Err(e).context("copie du nouveau binaire");
        }
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            std::fs::set_permissions(current, std::fs::Permissions::from_mode(0o755))
                .context("chmod +x")?;
        }
        Ok(())
    }

    /// Stages the downloaded release `archive` to the fixed staging path, then
    /// runs the privileged helper (`sudo -n <helper>`, no args — #422). The
    /// helper verifies the archive sha256 against the official release
    /// checksums and installs it over the fixed target itself.
    pub(crate) fn self_install(archive: &std::path::Path) -> Result<()> {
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
            "helper privilegie en echec: {}",
            String::from_utf8_lossy(&out.stderr).trim()
        );
        tracing::info!("binaire installe via {}", Self::SELF_INSTALL_HELPER);
        Ok(())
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
        let exe = exe_path()?;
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
        let exe = exe_path()?;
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
        if old != exe && old.exists() {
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
        match exe_path() {
            Ok(exe) => Self::cleanup_old_binary_at(exe),
            Err(_) => false,
        }
    }

    /// Sets what to save before a restart (#837): `exec()` and
    /// `process::exit` leave without the orderly shutdown. Set once.
    pub fn set_before_restart(&self, f: impl Fn() + Send + Sync + 'static) {
        let _ = self.before_restart.set(Box::new(f));
    }

    fn run_before_restart(&self) {
        if let Some(f) = self.before_restart.get() {
            f();
        }
    }

    /// Restarts after an update (#309/#422): via the privileged helper when it
    /// is allowed (system install), else re-exec self — cross-platform, works
    /// for user installs on Linux/Windows/macOS without any service manager.
    pub fn restart_service(&self) -> Result<String> {
        self.run_before_restart();
        let service = self.config.bin_name.clone();
        match self.install_mode() {
            Some(InstallMode::Helper) => {
                let argv = Self::restart_argv();
                let out = std::process::Command::new(&argv[0])
                    .args(&argv[1..])
                    .output()
                    .context("lancement du helper privilegie")?;
                anyhow::ensure!(
                    out.status.success(),
                    "redemarrage en echec: {}",
                    String::from_utf8_lossy(&out.stderr).trim()
                );
                Ok(format!("service {service} redemarre"))
            }
            _ => {
                Self::restart_self().context("redemarrage (re-exec)")?;
                Ok(format!("processus {service} redemarre (re-exec)"))
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_helper_is_used_only_when_needed_and_allowed_984() {
        let mode = Updater::install_mode_for;
        assert_eq!(
            mode(true, || panic!("not asked")),
            Some(InstallMode::Direct)
        );
        assert_eq!(mode(false, || true), Some(InstallMode::Helper));
        // By hand, and a restart that re-execs even if the helper file is there.
        assert_eq!(mode(false, || false), None);
    }

    #[test]
    fn a_folder_is_writable_when_a_file_can_be_written_984() {
        let dir = tempfile::tempdir().unwrap();
        assert!(folder_writable(dir.path()));
        assert_eq!(std::fs::read_dir(dir.path()).unwrap().count(), 0);
        assert!(!folder_writable(&dir.path().join("missing")));
    }

    #[test]
    fn the_hook_set_before_restart_runs_once_per_restart_837() {
        use std::sync::atomic::{AtomicUsize, Ordering};
        let u = Updater::new(crate::UpdaterConfig::default());
        u.run_before_restart(); // no hook: nothing to run
        let runs = std::sync::Arc::new(AtomicUsize::new(0));
        let r = runs.clone();
        u.set_before_restart(move || {
            r.fetch_add(1, Ordering::SeqCst);
        });
        u.run_before_restart();
        assert_eq!(runs.load(Ordering::SeqCst), 1);
    }

    #[test]
    fn restart_self_refuses_when_env_guard_set_422() {
        // Safety: test-only env var, unique to this test; no other test
        // reads it and the process is single-purpose (test binary).
        unsafe { std::env::set_var("AURIS_NO_SELF_RESTART", "1") };
        assert!(Updater::restart_self().is_err());
        unsafe { std::env::remove_var("AURIS_NO_SELF_RESTART") };
    }

    /// Runs `test` again from a copy of this test binary installed at `exe`,
    /// with `var` set to its directory. `cp` makes the copy so that this process
    /// never holds it open for writing: a child spawned by another test thread
    /// would inherit that descriptor until it execs, and running the copy
    /// meanwhile fails with "Text file busy" (#938).
    #[cfg(target_os = "linux")]
    fn run_from_copy(exe: &std::path::Path, var: &str, test: &str) {
        let copied = std::process::Command::new("cp")
            .arg(std::env::current_exe().unwrap())
            .arg(exe)
            .status()
            .unwrap();
        assert!(copied.success(), "cp: {copied}");
        let out = std::process::Command::new(exe)
            .args(["--exact", &format!("install::tests::{test}")])
            .env(var, exe.parent().unwrap())
            .output()
            .unwrap();
        let text = String::from_utf8_lossy(&out.stdout);
        assert!(out.status.success() && text.contains("1 passed"), "{text}");
    }

    /// Runs itself again from a copy of the test binary, installed as `auris`
    /// in a temp dir: only a real process shows `/proc/self/exe` following a
    /// rename. Linux only: Windows locks a running executable differently.
    #[cfg(target_os = "linux")]
    #[test]
    fn two_installs_without_restart_keep_the_same_target() {
        const CHILD: &str = "AURIS_TEST_INSTALL_DIR";
        if let Some(dir) = std::env::var_os(CHILD) {
            let dir = std::path::PathBuf::from(dir);
            let target = dir.join("auris");
            for version in ["v1", "v2"] {
                let new_exe = dir.join("new");
                std::fs::write(&new_exe, version).unwrap();
                Updater::install_binary(&new_exe).unwrap();
                assert_eq!(std::fs::read_to_string(&target).unwrap(), version);
            }
            // The restart re-execs this path, never the `.old` backup.
            assert_eq!(exe_path().unwrap(), target);
            // The startup cleanup drops the backup only.
            assert!(Updater::cleanup_old_binary());
            assert!(target.exists());
            return;
        }
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().canonicalize().unwrap();
        run_from_copy(
            &root.join("auris"),
            CHILD,
            "two_installs_without_restart_keep_the_same_target",
        );
    }

    #[test]
    fn instance_started_from_backup_targets_the_installed_binary() {
        let dir = tempfile::tempdir().unwrap();
        let old = dir.path().join("auris.old");
        let installed = dir.path().join("auris");
        std::fs::write(&old, b"old").unwrap();
        // No installed sibling: nothing better, the path is kept.
        assert_eq!(installed_path(old.clone()), old);
        std::fs::write(&installed, b"new").unwrap();
        assert_eq!(installed_path(old), installed);
        assert_eq!(installed_path(installed.clone()), installed);
    }

    #[test]
    fn a_failed_install_keeps_the_binary() {
        let dir = tempfile::tempdir().unwrap();
        let exe = dir.path().join("auris");
        std::fs::write(&exe, b"v1").unwrap();
        let missing = dir.path().join("missing");
        assert!(Updater::install_at(&exe, &missing).is_err());
        assert_eq!(std::fs::read(&exe).unwrap(), b"v1");
    }

    /// An instance already restarted from `auris.old` (code that followed the
    /// rename) must target `auris`: update, restart and cleanup keep working.
    #[cfg(target_os = "linux")]
    #[test]
    fn instance_running_from_backup_recovers_to_installed_binary() {
        const CHILD: &str = "AURIS_TEST_BACKUP_DIR";
        if let Some(dir) = std::env::var_os(CHILD) {
            let dir = std::path::PathBuf::from(dir);
            let target = dir.join("auris");
            assert_eq!(
                std::fs::read_link("/proc/self/exe").unwrap(),
                dir.join("auris.old")
            );
            assert_eq!(exe_path().unwrap(), target);
            let new_exe = dir.join("new");
            std::fs::write(&new_exe, "v3").unwrap();
            Updater::install_binary(&new_exe).unwrap();
            assert_eq!(std::fs::read_to_string(&target).unwrap(), "v3");
            assert!(Updater::cleanup_old_binary());
            assert!(target.exists());
            return;
        }
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().canonicalize().unwrap();
        std::fs::write(root.join("auris"), "v2").unwrap();
        run_from_copy(
            &root.join("auris.old"),
            CHILD,
            "instance_running_from_backup_recovers_to_installed_binary",
        );
    }

    #[test]
    fn a_backup_is_never_the_target() {
        let dir = tempfile::tempdir().unwrap();
        let exe = dir.path().join("auris.old");
        std::fs::write(&exe, b"running").unwrap();
        assert!(Updater::install_at(&exe, &exe).is_err());
        assert!(!Updater::cleanup_old_binary_at(&exe));
        assert!(exe.exists());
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
}
