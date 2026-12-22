//! Auris run from its container image (#952). The binary belongs to the image:
//! one installed in place is lost when the container is recreated, so the
//! install is refused, and only stable releases are looked up, never a nightly.

use anyhow::Result;
use auris_core::UpdateInfo;

use crate::{UpdateChannel, Updater};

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

    /// Stable check of an image: no published release is not an error, and a
    /// newer one says how a container is updated.
    pub(crate) fn check_image(&self) -> Result<UpdateInfo> {
        match self.check_stable() {
            Ok(mut info) => {
                info.latest_version = info.latest_version.trim_start_matches('v').to_string();
                if info.update_available {
                    info.notes = Some(match info.notes {
                        Some(notes) => format!("{HOW_TO_UPDATE}\n\n{notes}"),
                        None => HOW_TO_UPDATE.to_string(),
                    });
                }
                Ok(info)
            }
            // GitHub answers 404 while no stable release is published.
            Err(e) if is_not_found(&e) => Ok(UpdateInfo {
                current_version: self.config.current_version.clone(),
                latest_version: self.config.current_version.clone(),
                update_available: false,
                release_url: None,
                checked_at: chrono::Utc::now().timestamp(),
                channel: UpdateChannel::Stable.as_str().to_string(),
                error: None,
                notes: None,
                published_at: None,
            }),
            Err(e) => Err(e),
        }
    }
}

fn is_not_found(e: &anyhow::Error) -> bool {
    e.downcast_ref::<reqwest::Error>()
        .and_then(reqwest::Error::status)
        == Some(reqwest::StatusCode::NOT_FOUND)
}

#[cfg(test)]
mod tests {
    use std::io::{Read, Write};
    use std::net::TcpListener;

    use super::*;
    use crate::UpdaterConfig;

    /// Stands for the GitHub API: it answers for the latest release only.
    fn github(status: &'static str, body: &'static str) -> String {
        let server = TcpListener::bind("127.0.0.1:0").unwrap();
        let base = format!("http://{}", server.local_addr().unwrap());
        std::thread::spawn(move || {
            for mut stream in server.incoming().flatten() {
                let mut request = [0u8; 4096];
                let _ = stream.read(&mut request);
                let latest = b"GET /repos/mjcc30/auris/releases/latest ";
                let status = if request.starts_with(latest) {
                    status
                } else {
                    "400 Bad Request"
                };
                let _ = write!(
                    stream,
                    "HTTP/1.1 {status}\r\ncontent-type: application/json\r\n\
                     content-length: {}\r\nconnection: close\r\n\r\n{body}",
                    body.len()
                );
            }
        });
        base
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
        // Outside the image a missing release is reported, as before.
        let u = updater(false, github("404 Not Found", "{}"));
        u.set_channel(UpdateChannel::Stable);
        assert!(u.check_lenient().error.is_some());
    }
}
