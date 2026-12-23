//! Integration tests for the updater (#309): a failed check must produce a
//! well-formed `UpdateInfo` (never a bare `{ "error": ... }` that the UI would
//! render as "vundefined"), and the privileged install argv must target the
//! sudo helper.

use auris_core::UpdateInfo;
use auris_updater::{UpdateChannel, Updater, UpdaterConfig};

#[test]
fn errored_info_is_well_formed_and_serializes_with_error() {
    let i = UpdateInfo::errored("0.9.0", "stable", "boom");
    assert_eq!(i.current_version, "0.9.0");
    assert_eq!(i.latest_version, "");
    assert!(!i.update_available);
    assert_eq!(i.error.as_deref(), Some("boom"));
    let v = serde_json::to_value(&i).unwrap();
    assert_eq!(v["error"], "boom");
    assert_eq!(v["latest_version"], "");
    assert_eq!(v["current_version"], "0.9.0");
    assert_eq!(v["channel"], "stable");
}

#[test]
fn error_field_is_omitted_when_none() {
    let i = UpdateInfo {
        current_version: "1.0.0".into(),
        latest_version: "1.0.1".into(),
        update_available: true,
        release_url: None,
        checked_at: 0,
        channel: "nightly".into(),
        error: None,
        notes: None,
        published_at: None,
    };
    let v = serde_json::to_value(&i).unwrap();
    assert!(v.get("error").is_none());
    assert!(v.get("notes").is_none());
    // #496: publication date omitted when None
    assert!(v.get("published_at").is_none());
    // deserializes back with error = None (serde default)
    let back: UpdateInfo = serde_json::from_value(v).unwrap();
    assert_eq!(back.error, None);
}

// #422: the privileged helper must be callable with exact args only — never
// user-controlled artifact/target paths (that was a root privesc: the sudoers
// rule without args allowed `sudo -n <helper> <any-file> <any-path>`).
#[test]
fn self_install_argv_targets_the_sudo_helper_without_args() {
    let argv = Updater::self_install_argv();
    assert_eq!(
        argv,
        vec!["sudo", "-n", "/usr/local/sbin/auris-self-install"]
    );
}

#[test]
fn restart_argv_is_the_only_allowed_argument() {
    let argv = Updater::restart_argv();
    assert_eq!(
        argv,
        vec![
            "sudo",
            "-n",
            "/usr/local/sbin/auris-self-install",
            "--restart"
        ]
    );
}

#[test]
fn staging_archive_has_a_fixed_path() {
    // Fixed path on purpose: the helper re-verifies the sha256 root-side, so a
    // writable staging file is safe; a caller-chosen path would not be (#422).
    assert!(Updater::STAGING_ARCHIVE.starts_with("/var/lib/auris/"));
    assert!(Updater::STAGING_ARCHIVE.ends_with(".tar.gz"));
}

#[test]
fn set_channel_switches_and_clears_last_check() {
    let u = Updater::new(UpdaterConfig {
        channel: UpdateChannel::Nightly,
        ..Default::default()
    });
    assert_eq!(u.channel(), UpdateChannel::Nightly);
    *u.last_check.lock().unwrap() = Some(UpdateInfo::errored("0.9.0", "nightly", "x"));
    u.set_channel(UpdateChannel::Stable);
    assert_eq!(u.channel(), UpdateChannel::Stable);
    assert!(u.last_check.lock().unwrap().is_none());
}

// #380: nightly availability must also compare the commit sha — a dirty local
// build newer than the published nightly release must still offer the update.
#[test]
fn nightly_available_by_date_when_published_newer() {
    assert!(Updater::nightly_update_available(
        1_800_000_000,
        1_700_000_000,
        "nightly-7fef8411",
        "19d4e3d-dirty"
    ));
}

#[test]
fn nightly_not_available_when_same_sha_and_older_date() {
    assert!(!Updater::nightly_update_available(
        1_700_000_000,
        1_800_000_000,
        "nightly-7fef8411",
        "7fef8411"
    ));
    // dirty suffix on the same commit is still the same build
    assert!(!Updater::nightly_update_available(
        1_700_000_000,
        1_800_000_000,
        "nightly-7fef8411",
        "7fef8411-dirty"
    ));
}

#[test]
fn nightly_available_when_sha_differs_even_if_local_build_newer() {
    assert!(Updater::nightly_update_available(
        1_700_000_000,
        1_800_000_000,
        "nightly-7fef8411",
        "19d4e3d-dirty"
    ));
}

#[test]
fn nightly_label_without_sha_falls_back_to_date_only() {
    assert!(!Updater::nightly_update_available(
        1_700_000_000,
        1_800_000_000,
        "nightly",
        "19d4e3d"
    ));
    assert!(Updater::nightly_update_available(
        1_900_000_000,
        1_800_000_000,
        "nightly",
        "19d4e3d"
    ));
}

#[test]
fn nightly_available_when_build_unix_unknown() {
    assert!(Updater::nightly_update_available(
        1_800_000_000,
        0,
        "nightly-7fef8411",
        "7fef8411"
    ));
    assert!(!Updater::nightly_update_available(
        0,
        0,
        "nightly-7fef8411",
        "7fef8411"
    ));
    // #957: without a commit, the publication date alone offers nothing.
    assert!(!Updater::nightly_update_available(
        1_800_000_000,
        0,
        "nightly-7fef8411",
        ""
    ));
}

// #380: release notes = release body without the `commit: <sha>` line of
// nightly labels; None when there is nothing to show.
#[test]
fn release_notes_drops_commit_line() {
    let body = "build auto\ncommit: 5dcccf0123456789abcdef\n- fix cover url\n- fix shards";
    assert_eq!(
        Updater::release_notes(Some(body)),
        Some("build auto\n- fix cover url\n- fix shards".to_string())
    );
}

#[test]
fn release_notes_none_when_empty_or_only_commit() {
    assert_eq!(Updater::release_notes(None), None);
    assert_eq!(Updater::release_notes(Some("")), None);
    assert_eq!(Updater::release_notes(Some("  \n ")), None);
    assert_eq!(Updater::release_notes(Some("commit: 5dcccf01")), None);
}
