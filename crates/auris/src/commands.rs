//! CLI utility commands: USB discovery, audio devices, WASAPI DoP setup, update.

use anyhow::{Context, Result};

use auris_player::{AudioOutput, all_mix_formats, device_mix_format, ensure_dop_carrier};
use auris_updater::{Updater, UpdaterConfig};

use crate::config::AppConfig;

/// Lists detected removable disks (USB), to create a `usb` source.
pub fn list_usb_devices() {
    let mounts = auris_sources::discover_removable();
    if mounts.is_empty() {
        println!("Aucun disque amovible détecté (branchez une clé USB / un disque externe).");
        return;
    }
    for m in mounts {
        println!("{}  ->  {}", m.label, m.path);
    }
    println!("\nAjoutez une source USB depuis l'interface web (Sources & réglages > USB).");
}

/// Lists detected output devices.
pub fn list_audio_devices() {
    let devices = AudioOutput::devices();
    if devices.is_empty() {
        println!("Aucun périphérique de sortie audio détecté.");
        return;
    }
    for d in devices {
        println!(
            "{} {}\n    taux: {:?}\n    I24 (DoP/DSD): {}  f32: {}  canaux max: {}",
            if d.is_default { "*" } else { " " },
            d.name,
            d.sample_rates,
            d.supports_i24,
            d.supports_f32,
            d.max_channels
        );
    }
    // On Windows, each endpoint's WASAPI mix format is what the audio
    // engine actually sends to the DAC in shared mode (cpal): a DoP stream
    // must be at this rate to arrive intact (DoP markers).
    let mix_formats = all_mix_formats();
    if !mix_formats.is_empty() {
        println!("Mix formats WASAPI (Default Format):");
        for (name, mix) in mix_formats {
            println!("    {name}: {mix}");
        }
    }
}

/// Writes the DAC's WASAPI "Default Format" as 24-bit PCM at the DoP carrier
/// (Windows only; no-op elsewhere). Run while idle — no playback
/// in progress — so the write persists in the registry; the audio engine
/// adopts it on the next DAC replug / service restart.
pub fn setup_dop_format(rate: u32, device: Option<String>) -> Result<()> {
    let name = device.as_deref();
    match ensure_dop_carrier(name, rate) {
        Ok(true) => println!(
            "Default Format ecrit en 24 bits / {rate} Hz pour {name:?} — rebranchez le DAC USB ou redemarrez le service audio Windows pour l'appliquer."
        ),
        Ok(false) => println!(
            "Default Format deja en {rate} Hz / 24 bits PCM (ou plateforme non concernee)."
        ),
        Err(e) => return Err(anyhow::anyhow!(e)),
    }
    if let Some(mix) = device_mix_format(name) {
        println!("mix format actuel du device: {mix}");
    }
    Ok(())
}

/// `true` for a binary run from a Cargo build folder, which a GitHub release must
/// never auto-replace (#206). Cargo keeps a `.cargo-lock` beside what it builds,
/// whatever the target folder is named (#976); no package or installer ships one.
fn exe_is_dev_build(path: &std::path::Path) -> bool {
    path.parent()
        .is_some_and(|dir| dir.join(".cargo-lock").is_file())
}

/// Whether `auris update` has something to install. An `Ok` check with `error`
/// set means the build cannot be compared with the nightly (#957): the owner
/// asked for the update, so it is installed.
fn owner_install_wanted(info: &auris_core::UpdateInfo) -> bool {
    info.update_available || info.error.is_some()
}

/// Checks and applies an update.
pub fn run_update(auto: bool) -> Result<()> {
    // Channel + current build read from config.toml / env, like the server (#201).
    let mut config = AppConfig::load(None)?;
    config.apply_env();
    let updater = Updater::new(UpdaterConfig {
        repo_owner: config.repo_owner.clone(),
        repo_name: config.repo_name.clone(),
        bin_name: "auris".into(),
        current_version: env!("CARGO_PKG_VERSION").into(),
        auto_check: false,
        channel: auris_updater::UpdateChannel::parse(&config.update_channel),
        build_unix: env!("AURIS_BUILD_UNIX").parse().unwrap_or(0),
        current_git: env!("AURIS_GIT_DESCRIBE").into(),
        commit_unix: env!("AURIS_COMMIT_UNIX").parse().ok(),
    });
    let info = updater.check().context("vérification des mises à jour")?;
    println!(
        "version courante: {} — dernière release ({}): {} ({})",
        info.current_version,
        info.channel,
        info.latest_version,
        if info.update_available {
            "mise à jour disponible"
        } else if info.error.is_some() {
            "comparaison impossible"
        } else {
            "à jour"
        }
    );
    if let Some(why) = &info.error {
        println!("{why}");
    }
    if let Some(url) = &info.release_url {
        println!("release: {url}");
    }
    // A build run from source does not self-replace: updating a dev build
    // goes through `git pull` + `cargo build` (#206).
    let exe = std::env::current_exe().context("binaire courant introuvable")?;
    if exe_is_dev_build(&exe) {
        println!(
            "build de développement détecté ({}) — mettez à jour depuis les sources : `git pull` puis `cargo build` (les releases GitHub ne remplacent que les binaires installés).",
            exe.display()
        );
        return Ok(());
    }
    if owner_install_wanted(&info) && !auto {
        println!("Lancement avec --auto pour appliquer la mise à jour.");
        return Ok(());
    }
    if owner_install_wanted(&info) {
        let res = updater.update().context("application de la mise à jour")?;
        println!(
            "→ {} (redémarrez Auris pour utiliser la nouvelle version)",
            res.latest_version
        );
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn auris_update_still_installs_on_a_build_that_cannot_be_compared_957() {
        let mut info = auris_core::UpdateInfo::errored("0.9.0", "nightly", "cannot be compared");
        info.latest_version = "nightly-5ce37b62".into();
        assert!(owner_install_wanted(&info));
        info.error = None;
        assert!(!owner_install_wanted(&info));
        info.update_available = true;
        assert!(owner_install_wanted(&info));
    }

    #[test]
    fn a_git_checkout_embeds_the_date_of_the_commit_978() {
        // `.git` is a file in a worktree, and absent from a source archive or the image.
        if !std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../../.git")
            .exists()
        {
            return;
        }
        // Without it, an older nightly would be offered again (#971).
        let date = env!("AURIS_COMMIT_UNIX").parse::<i64>();
        assert!(
            date.is_ok_and(|d| d > 0),
            "build.rs embedded no commit date"
        );
    }

    #[test]
    fn a_build_is_told_from_an_install_whatever_the_folder_976() {
        let dir = std::env::temp_dir().join(format!("auris-976-{}", std::process::id()));
        let program = |folder: &str, beside: &[&str]| {
            let folder = dir.join(folder);
            std::fs::create_dir_all(&folder).unwrap();
            for name in beside {
                std::fs::write(folder.join(name), "").unwrap();
            }
            folder.join("auris")
        };
        for folder in [
            "target-976/debug",
            "cache/armv7-unknown-linux-gnueabihf/release",
        ] {
            assert!(
                exe_is_dev_build(&program(folder, &[".cargo-lock"])),
                "{folder}"
            );
        }
        for (folder, beside) in [
            // .deb, .rpm, install.sh, disk images, Docker image
            ("usr/local/bin", &["auris.old"][..]),
            // Windows installer
            ("Program Files/Auris", &["auris-launcher.exe", "auris.ico"]),
            // portable archive, unpacked in a folder that happens to be named `target`
            ("target/portable", &["auris-launcher.exe"]),
        ] {
            assert!(!exe_is_dev_build(&program(folder, beside)), "{folder}");
        }
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn the_build_folder_of_this_cargo_is_recognised_976() {
        // The real layout: the test itself runs from somewhere below a profile folder.
        let test = std::env::current_exe().unwrap();
        let profile = test
            .ancestors()
            .find(|d| d.join(".cargo-lock").is_file())
            .expect("Cargo locks the folder of a profile");
        assert!(exe_is_dev_build(&profile.join("auris")));
    }
}
