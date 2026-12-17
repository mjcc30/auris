//! Nightly channel (#201): label and availability of the rolling `nightly`
//! release, compared with the current build by date and commit sha.

use crate::Updater;

/// Parse une date ISO 8601 / RFC 3339 (ex. « 2026-12-01T04:00:00Z ») en timestamp Unix.
fn parse_iso8601(s: &str) -> Option<i64> {
    chrono::DateTime::parse_from_rfc3339(s)
        .ok()
        .map(|d| d.timestamp())
}

impl Updater {
    /// Label `nightly-<sha8>` from the release body (`commit: <sha>`).
    pub(crate) fn nightly_label(rel: &serde_json::Value) -> String {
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

    pub(crate) fn nightly_published_unix(rel: &serde_json::Value) -> i64 {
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
}
