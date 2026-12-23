//! Auris run from its container image (#952). The binary belongs to the image:
//! one installed in place is lost when the container is recreated, so the
//! install is refused, and only stable releases are looked up, never a nightly.

use anyhow::Result;
use auris_core::UpdateInfo;

use crate::Updater;

/// Set to `1` by the Dockerfile. Explicit on purpose: a binary someone installed
/// in a container of their own keeps updating itself.
const IMAGE_ENV: &str = "AURIS_CONTAINER_IMAGE";

const REFUSAL: &str = "Auris runs from its container image, so it is not updated in place: \
pull the new image and recreate the container (docker compose pull && docker compose up -d)";

/// Heads the release notes, the only server text the update notice shows.
const HOW_TO_UPDATE: &str = "Container image: to update, pull the new image and recreate the \
container. The install button cannot update a container.";

pub(crate) fn from_env() -> bool {
    std::env::var_os(IMAGE_ENV).is_some_and(|v| v == "1")
}

impl Updater {
    pub(crate) fn ensure_self_update(&self) -> Result<()> {
        anyhow::ensure!(!self.from_image, REFUSAL);
        Ok(())
    }

    /// Stable check of an image: a newer release says how a container is
    /// updated.
    pub(crate) fn check_image(&self) -> Result<UpdateInfo> {
        let mut info = self.check_stable()?;
        info.latest_version = info.latest_version.trim_start_matches('v').to_string();
        if info.update_available {
            info.notes = Some(match info.notes {
                Some(notes) => format!("{HOW_TO_UPDATE}\n\n{notes}"),
                None => HOW_TO_UPDATE.to_string(),
            });
        }
        Ok(info)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{UpdateChannel, UpdaterConfig, fake_github};

    fn github(status: &'static str, body: &'static str) -> String {
        fake_github::serve("latest", status, body).0
    }

    /// Version 0.9.0 on the default (nightly) channel.
    fn updater(from_image: bool, api_base: String) -> Updater {
        let mut u = Updater::new(UpdaterConfig {
            current_version: "0.9.0".into(),
            ..Default::default()
        });
        u.from_image = from_image;
        u.api_base = api_base;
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
}
