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
    };
    let v = serde_json::to_value(&i).unwrap();
    assert!(v.get("error").is_none());
    // deserializes back with error = None (serde default)
    let back: UpdateInfo = serde_json::from_value(v).unwrap();
    assert_eq!(back.error, None);
}

#[test]
fn self_install_argv_targets_the_sudo_helper() {
    let argv = Updater::self_install_argv(
        std::path::Path::new("/tmp/auris-nightly-1/auris"),
        std::path::Path::new("/usr/local/bin/auris"),
    );
    assert_eq!(
        argv,
        vec![
            "sudo",
            "-n",
            "/usr/local/sbin/auris-self-install",
            "/tmp/auris-nightly-1/auris",
            "/usr/local/bin/auris"
        ]
    );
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
