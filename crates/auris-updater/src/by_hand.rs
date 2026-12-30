//! Installs that someone has to update by hand: the install is refused before
//! any download, and the notes of an available update start with what to do.
//!
//! - The container image (#952): a binary installed in place is lost when the
//!   container is recreated. Only stable releases are looked up, never a nightly.
//! - A system install without the root helper (#984).

use anyhow::Result;
use auris_core::UpdateInfo;

use crate::Updater;

/// Set to `1` by the Dockerfile. Explicit on purpose: a binary someone installed
/// in a container of their own keeps updating itself.
const IMAGE_ENV: &str = "AURIS_CONTAINER_IMAGE";

/// What to say about one kind of install.
struct ByHand {
    refusal: &'static str,
    /// Heads the release notes, the only server text the update notice shows.
    notes: &'static str,
}

const IMAGE: ByHand = ByHand {
    refusal: "Auris runs from its container image, so it is not updated in place: \
pull the new image and recreate the container (docker compose pull && docker compose up -d)",
    notes: "Container image: to update, pull the new image and recreate the \
container. The install button cannot update a container.",
};

const WINDOWS: ByHand = ByHand {
    refusal: "Auris may not replace its own program here: download auris-setup-x64.exe from \
https://github.com/mjcc30/auris/releases and run it. Your library and settings are kept.",
    notes: "To update, download auris-setup-x64.exe from \
https://github.com/mjcc30/auris/releases and run it. Your library and settings are kept. \
The install button cannot update this installation.",
};

const UNIX: ByHand = ByHand {
    refusal: "Auris may not replace its own program here. Update it the way it was installed: \
the new .deb or .rpm from https://github.com/mjcc30/auris/releases, or install.sh run again as \
root (with --nightly for a nightly). Your library and settings are kept.",
    notes: "To update, install the new .deb or .rpm from \
https://github.com/mjcc30/auris/releases, or run install.sh again as root (with --nightly for a \
nightly). Your library and settings are kept. The install button cannot update this installation.",
};

impl ByHand {
    /// `os` as `std::env::consts` spells it.
    fn system_install(os: &str) -> &'static Self {
        if os == "windows" { &WINDOWS } else { &UNIX }
    }
}

pub(crate) fn from_env() -> bool {
    std::env::var_os(IMAGE_ENV).is_some_and(|v| v == "1")
}

impl Updater {
    /// `None` when this install can update itself.
    fn by_hand(&self) -> Option<&'static ByHand> {
        if self.from_image {
            return Some(&IMAGE);
        }
        match self.install_mode() {
            Some(_) => None,
            None => Some(ByHand::system_install(std::env::consts::OS)),
        }
    }

    pub(crate) fn ensure_self_update(&self) -> Result<()> {
        match self.by_hand() {
            Some(by_hand) => anyhow::bail!(by_hand.refusal),
            None => Ok(()),
        }
    }

    /// Heads the notes of an available update with what to do by hand, if needed.
    pub(crate) fn say_how_to_update(&self, info: &mut UpdateInfo) {
        if !info.update_available {
            return;
        }
        if let Some(by_hand) = self.by_hand() {
            info.notes = Some(match info.notes.take() {
                Some(notes) => format!("{}\n\n{notes}", by_hand.notes),
                None => by_hand.notes.to_string(),
            });
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{UpdateChannel, UpdaterConfig, fake_github};

    fn github(status: &'static str, body: &'static str) -> String {
        fake_github::serve("latest", status, body).0
    }

    /// Version 0.9.0 on the nightly channel, whatever the default of this build.
    fn updater(from_image: bool, api_base: String) -> Updater {
        let mut u = Updater::new(UpdaterConfig {
            current_version: "0.9.0".into(),
            channel: UpdateChannel::Nightly,
            ..Default::default()
        });
        u.from_image = from_image;
        u.api_base = api_base;
        u
    }

    /// A program folder nobody can write in, whatever the account of the tests.
    fn system_install(api_base: String) -> Updater {
        let mut u = updater(false, api_base);
        u.program_dir = Some(std::env::temp_dir().join("auris-984-no-such-folder"));
        u
    }

    #[test]
    fn an_image_follows_the_stable_channel_only() {
        let image = updater(true, String::new());
        assert_eq!(image.channel(), UpdateChannel::Stable);
        image.set_channel(UpdateChannel::Nightly);
        assert_eq!(image.channel(), UpdateChannel::Stable);
        assert_eq!(
            updater(false, String::new()).channel(),
            UpdateChannel::Nightly
        );
    }

    #[test]
    fn an_image_refuses_the_in_place_install_before_any_download() {
        // Nothing listens there: a request would fail with another message.
        let err = updater(true, "http://127.0.0.1:9".into())
            .update()
            .unwrap_err();
        assert!(format!("{err:#}").contains("pull the new image"), "{err:#}");
    }

    #[test]
    fn no_published_stable_release_is_not_an_error_for_an_image() {
        let info = updater(true, github("404 Not Found", "{}")).check_lenient();
        assert_eq!(info.error, None);
        assert!(!info.update_available);
        assert_eq!(info.latest_version, "0.9.0");
        assert_eq!(info.channel, "stable");
    }

    #[test]
    fn a_newer_stable_release_says_to_pull_the_image() {
        let release = r#"{"tag_name":"v1.0.0","body":"- a fix"}"#;
        let info = updater(true, github("200 OK", release)).check().unwrap();
        assert!(info.update_available);
        // The interface writes the "v" itself.
        assert_eq!(info.latest_version, "1.0.0");
        let notes = info.notes.unwrap();
        assert!(notes.starts_with("Container image:"), "{notes}");
        assert!(notes.ends_with("- a fix"), "{notes}");
    }

    #[test]
    fn the_release_of_the_image_itself_is_no_notice() {
        let release = r#"{"tag_name":"v0.9.0","body":"- a fix"}"#;
        let info = updater(true, github("200 OK", release)).check().unwrap();
        assert!(!info.update_available);
        assert_eq!(info.notes.as_deref(), Some("- a fix"));
    }

    #[test]
    fn a_failing_check_stays_an_error() {
        let info = updater(true, github("500 Internal Server Error", "{}")).check_lenient();
        assert!(info.error.is_some());
    }

    #[test]
    fn a_folder_that_cannot_be_written_refuses_before_any_download_984() {
        for channel in [UpdateChannel::Stable, UpdateChannel::Nightly] {
            let (api, requests) = fake_github::serve("latest", "200 OK", "{}");
            let u = system_install(api);
            u.set_channel(channel);
            let err = format!("{:#}", u.update().unwrap_err());
            assert_eq!(err, ByHand::system_install(std::env::consts::OS).refusal);
            assert!(requests.lock().unwrap().is_empty());
        }
    }

    #[test]
    fn each_system_names_its_own_way_to_update_984() {
        for (os, wanted, other) in [
            ("windows", "auris-setup-x64.exe", ".deb"),
            ("linux", ".deb or .rpm", ".exe"),
        ] {
            let by_hand = ByHand::system_install(os);
            for text in [by_hand.refusal, by_hand.notes] {
                assert!(text.contains(wanted), "{os}: {text}");
                assert!(!text.contains(other), "{os}: {text}");
                assert!(text.contains("library and settings are kept"), "{text}");
            }
        }
        assert!(UNIX.notes.contains("install.sh again as root"));
    }

    #[test]
    fn the_notes_of_a_system_install_start_with_how_to_update_984() {
        let release = r#"{"tag_name":"v1.0.0","body":"- a fix"}"#;
        let u = system_install(github("200 OK", release));
        u.set_channel(UpdateChannel::Stable);
        let notes = u.check().unwrap().notes.unwrap();
        assert!(notes.starts_with("To update, "), "{notes}");
        assert!(notes.ends_with("\n\n- a fix"), "{notes}");

        // Its channel is not forced, unlike the one of an image.
        let nightly = r#"{"tag_name":"nightly","published_at":"2026-12-22T04:00:00Z",
            "body":"commit: 5ce37b62aaaabbbbccccddddeeeeffff00001111"}"#;
        let mut u = system_install(fake_github::serve("tags/nightly", "200 OK", nightly).0);
        u.config.current_git = "fd85eb8".into();
        let info = u.check().unwrap();
        assert_eq!(info.channel, "nightly");
        assert!(info.notes.unwrap().starts_with("To update, "));
    }

    #[test]
    fn nothing_is_added_when_there_is_nothing_to_do_by_hand_984() {
        let same = r#"{"tag_name":"v0.9.0","body":"- a fix"}"#;
        let newer = r#"{"tag_name":"v1.0.0","body":"- a fix"}"#;
        // Up to date, then an install that can write its folder.
        for u in [
            system_install(github("200 OK", same)),
            updater(false, github("200 OK", newer)),
        ] {
            u.set_channel(UpdateChannel::Stable);
            assert_eq!(u.check().unwrap().notes.as_deref(), Some("- a fix"));
        }
    }
}
