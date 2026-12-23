//! Stable channel: the latest `v*` release, compared with the current version.

use anyhow::Result;
use auris_core::UpdateInfo;

use crate::{UpdateChannel, Updater};

impl Updater {
    /// Stable channel: latest `v*` release (semver) from the GitHub API (#425).
    pub(crate) fn check_stable(&self) -> Result<UpdateInfo> {
        let rel = match self.fetch_release("latest") {
            Ok(rel) => rel,
            // GitHub answers 404 while no stable release is published (#957).
            Err(e) if is_not_found(&e) => return Ok(self.no_stable_release()),
            Err(e) => return Err(e),
        };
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

    fn no_stable_release(&self) -> UpdateInfo {
        UpdateInfo {
            current_version: self.config.current_version.clone(),
            latest_version: self.config.current_version.clone(),
            update_available: false,
            release_url: None,
            checked_at: chrono::Utc::now().timestamp(),
            channel: UpdateChannel::Stable.as_str().to_string(),
            error: None,
            notes: None,
            published_at: None,
        }
    }
}

fn is_not_found(e: &anyhow::Error) -> bool {
    e.downcast_ref::<reqwest::Error>()
        .and_then(reqwest::Error::status)
        == Some(reqwest::StatusCode::NOT_FOUND)
}
