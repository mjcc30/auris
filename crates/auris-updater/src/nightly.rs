//! Nightly channel (#201): label and availability of the rolling `nightly`
//! release, compared with the current build by date and commit sha.

use anyhow::Result;
use auris_core::UpdateInfo;

use crate::Updater;

/// Why a build whose stamp names no commit gets no nightly offer (#957).
const UNKNOWN_COMMIT: &str = "the commit of this build is unknown, so it cannot be compared \
with the nightly (`auris update` installs the nightly anyway)";

/// Commit of a build stamp: `<sha>` or `<tag>-<n>-g<sha>`, with or without
/// `-dirty`. None when the stamp names no commit (`unknown`, empty, a bare tag).
fn stamp_commit(stamp: &str) -> Option<&str> {
    let stamp = stamp.trim();
    let stamp = stamp.strip_suffix("-dirty").unwrap_or(stamp);
    let sha = stamp.rsplit_once("-g").map_or(stamp, |(_, sha)| sha);
    (sha.len() >= 7 && sha.bytes().all(|b| b.is_ascii_hexdigit())).then_some(sha)
}

/// Parse une date ISO 8601 / RFC 3339 (ex. « 2026-12-01T04:00:00Z ») en timestamp Unix.
fn parse_iso8601(s: &str) -> Option<i64> {
    chrono::DateTime::parse_from_rfc3339(s)
        .ok()
        .map(|d| d.timestamp())
}

/// Ordering key of a version string: `(major, minor, patch)` base, then
/// `0` for a plain release or `1` for a nightly, then the nightly stamp.
type VersionKey = ((u64, u64, u64), u8, u64);

/// Parse `X.Y.Z` (release) or `X.Y.Z-nightly.YYYYMMDDHH` (nightly, #530);
/// a leading `v` is ignored. Anything else (bad stamp length, other
/// pre-release) is `None`, so an unknown format never triggers an update.
fn version_key(v: &str) -> Option<VersionKey> {
    let v = semver::Version::parse(v.trim().trim_start_matches('v')).ok()?;
    let base = (v.major, v.minor, v.patch);
    if v.pre.is_empty() {
        return Some((base, 0, 0));
    }
    let stamp = v.pre.as_str().strip_prefix("nightly.")?;
    if stamp.len() != 10 || !stamp.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    Some((base, 1, stamp.parse().ok()?))
}

/// Words of the `commit: <sha> <unix date>` line that nightly.yml writes in the
/// release body. A nightly published before #971 has no date.
fn commit_line(rel: &serde_json::Value) -> impl Iterator<Item = &str> {
    rel["body"]
        .as_str()
        .and_then(|b| b.lines().find_map(|l| l.strip_prefix("commit: ")))
        .unwrap_or("")
        .split_whitespace()
}

impl Updater {
    /// Base-aware nightly comparison (#530): true when `candidate` is strictly
    /// newer than `current`. A nightly beats the same base's release, a higher
    /// base beats any nightly of a lower base, same-base nightlies compare by
    /// stamp. Pure function: no network, no clock.
    pub fn nightly_version_newer(candidate: &str, current: &str) -> bool {
        matches!((version_key(candidate), version_key(current)), (Some(a), Some(b)) if a > b)
    }

    /// Label `nightly-<sha8>` from the release body (see [`commit_line`]).
    pub(crate) fn nightly_label(rel: &serde_json::Value) -> String {
        let sha = commit_line(rel).next().unwrap_or("");
        if sha.len() >= 8 {
            format!("nightly-{}", &sha[..8])
        } else {
            rel["tag_name"].as_str().unwrap_or("nightly").to_string()
        }
    }

    pub(crate) fn nightly_published_unix(rel: &serde_json::Value) -> i64 {
        rel["published_at"]
            .as_str()
            .or_else(|| rel["updated_at"].as_str())
            .and_then(parse_iso8601)
            .unwrap_or(0)
    }

    /// Nightly channel availability (#380): true when the rolling release was
    /// published after the current build, OR when the label's commit sha8
    /// (`nightly-<sha8>`) differs from the commit of the current build. Always
    /// false when the build stamp names no commit (#957). Pure function so it
    /// can be unit-tested without network.
    pub fn nightly_update_available(
        published_unix: i64,
        build_unix: i64,
        label: &str,
        current_git: &str,
    ) -> bool {
        let Some(current) = stamp_commit(current_git) else {
            return false;
        };
        if published_unix > 0 && published_unix > build_unix {
            return true;
        }
        let label_sha = label
            .strip_prefix("nightly-")
            .map(|s| s.get(..8).unwrap_or(s));
        label_sha.is_some_and(|l| {
            // `git describe --always` may abbreviate to 7 chars while the
            // label carries 8: compare on the common prefix (#411).
            let n = l.len().min(current.len());
            l[..n] != current[..n]
        })
    }

    /// Nightly channel (#201): available when the `nightly` release was published
    /// after this build, or when its commit differs from this binary's (#380: a
    /// local "dirty" build must still offer the update when it is newer than the
    /// published release by its build date). Never when the commit of the release
    /// is older than the one of this binary (#971, commit dates, not build dates),
    /// if both are known. A build that cannot be compared says so in `error`.
    pub(crate) fn check_nightly(&self) -> Result<UpdateInfo> {
        let rel = self.fetch_release("nightly")?;
        let published_unix = Self::nightly_published_unix(&rel);
        let label = Self::nightly_label(&rel);
        let nightly_unix = commit_line(&rel).nth(1).and_then(|d| d.parse::<i64>().ok());
        let older = nightly_unix
            .zip(self.config.commit_unix)
            .is_some_and(|(nightly, current)| nightly < current);
        let available = !older
            && Self::nightly_update_available(
                published_unix,
                self.config.build_unix,
                &label,
                &self.config.current_git,
            );
        let unknown = stamp_commit(&self.config.current_git).is_none();
        Ok(UpdateInfo {
            current_version: self.config.current_version.clone(),
            latest_version: label,
            update_available: available,
            release_url: Some(self.release_tag_url("nightly")),
            checked_at: chrono::Utc::now().timestamp(),
            channel: self.channel().as_str().to_string(),
            error: unknown.then(|| UNKNOWN_COMMIT.to_string()),
            notes: Self::release_notes(rel["body"].as_str()),
            published_at: Self::release_published_at(&rel),
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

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

    #[test]
    fn nightly_version_newer_matrix_530() {
        let n = Updater::nightly_version_newer;
        // Nightly beats the same base's release, never the reverse.
        assert!(n("0.9.0-nightly.2026121804", "0.9.0"));
        assert!(!n("0.9.0", "0.9.0-nightly.2026121804"));
        // Same base: later stamp wins; equal stamp is not an update.
        assert!(n("0.9.0-nightly.2026121805", "0.9.0-nightly.2026121804"));
        assert!(!n("0.9.0-nightly.2026121804", "0.9.0-nightly.2026121805"));
        assert!(!n("0.9.0-nightly.2026121804", "0.9.0-nightly.2026121804"));
        // Day/month rollover is ordered by the stamp, not by text length.
        assert!(n("0.9.0-nightly.2027010100", "0.9.0-nightly.2026123123"));
        // Higher base beats a nightly of a lower base, even an older stamp.
        assert!(n("0.10.0", "0.9.0-nightly.2026121804"));
        assert!(n("0.9.1-nightly.2026010100", "0.9.0-nightly.2026121804"));
        assert!(!n("0.9.0-nightly.2026121804", "0.10.0"));
        // Releases: plain semver order, `v` prefix tolerated.
        assert!(n("v1.0.0", "0.9.9"));
        assert!(!n("1.0.0", "1.0.0"));
        // Malformed input never offers an update.
        assert!(!n("0.9.0-nightly.202612180", "0.8.0"));
        assert!(!n("0.9.0-nightly.20261218xx", "0.8.0"));
        assert!(!n("0.9.0-beta.1", "0.8.0"));
        assert!(!n("garbage", "0.8.0"));
        assert!(!n("1.0.0", ""));
    }
}
