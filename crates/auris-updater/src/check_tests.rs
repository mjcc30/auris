//! What a check offers, against a local stand-in for GitHub (#957).

use crate::{UpdateChannel, Updater, UpdaterConfig, fake_github};

/// Published long after the build date of `updater` (0): the date rule alone
/// would offer it.
const NIGHTLY: &str = r#"{"tag_name":"nightly","published_at":"2026-12-22T04:00:00Z",
    "body":"commit: 5ce37b62aaaabbbbccccddddeeeeffff00001111"}"#;

/// Published before the build date used by the commit comparisons.
const OLD_NIGHTLY: &str = r#"{"tag_name":"nightly","published_at":"2026-12-01T22:35:24Z",
    "body":"commit: 5ce37b62aaaabbbbccccddddeeeeffff00001111"}"#;

fn updater(current_git: &str, build_unix: i64, api_base: String) -> Updater {
    let mut u = Updater::new(UpdaterConfig {
        current_version: "0.9.0".into(),
        current_git: current_git.into(),
        build_unix,
        // Named: the default depends on how the tests are built (#978).
        channel: UpdateChannel::Nightly,
        ..Default::default()
    });
    u.from_image = false;
    u.api_base = api_base;
    u
}

#[test]
fn a_build_without_a_known_commit_is_not_offered_the_nightly_957() {
    for stamp in ["unknown", "", "unknown-dirty", "v0.9.0", "v0.9.0-dirty"] {
        let (api, _) = fake_github::serve("tags/nightly", "200 OK", NIGHTLY);
        let info = updater(stamp, 0, api).check().unwrap();
        assert!(!info.update_available, "{stamp:?}");
        let why = info.error.expect("the check says why");
        assert!(why.contains("cannot be compared"), "{why}");
        assert_eq!(info.latest_version, "nightly-5ce37b62");
    }
}

#[test]
fn a_manual_install_is_not_refused_to_an_unknown_build_957() {
    // A release without any asset: the install stops there, before the disk.
    let (api, _) = fake_github::serve("tags/nightly", "200 OK", NIGHTLY);
    let err = updater("unknown", 0, api).update().unwrap_err();
    assert!(format!("{err:#}").contains("introuvable"), "{err:#}");
}

#[test]
fn a_describe_stamp_is_compared_on_its_commit_957() {
    let after = 1_900_000_000;
    let offered = |stamp: &str| {
        let (api, _) = fake_github::serve("tags/nightly", "200 OK", OLD_NIGHTLY);
        let info = updater(stamp, after, api).check().unwrap();
        assert_eq!(info.error, None, "{stamp}");
        info.update_available
    };
    for same in [
        "v0.9.0-56-g5ce37b62",
        "v0.9.0-56-g5ce37b62-dirty",
        "base-338-4-g5ce37b6",
        "5ce37b6",
        "5ce37b6-dirty",
    ] {
        assert!(!offered(same), "{same}");
    }
    for other in [
        "v0.9.0-12-g1234567",
        "v0.9.0-12-g1234567-dirty",
        "fd85eb8-dirty",
    ] {
        assert!(offered(other), "{other}");
    }
}

#[test]
fn a_named_channel_wins_over_the_default_of_the_build_971() {
    for default in [UpdateChannel::Stable, UpdateChannel::Nightly] {
        let parse = |s| UpdateChannel::parse_or(s, default);
        assert_eq!(parse("nightly"), UpdateChannel::Nightly);
        assert_eq!(parse("stable"), UpdateChannel::Stable);
        assert_eq!(parse("zzz"), default);
    }
}

#[test]
fn only_a_build_given_stable_follows_it_by_default_971() {
    let of = UpdateChannel::of_build;
    assert_eq!(of(Some("stable")), UpdateChannel::Stable);
    for other in [None, Some(""), Some("nightly")] {
        assert_eq!(of(other), UpdateChannel::Nightly, "{other:?}");
    }
}

#[test]
fn a_nightly_older_than_the_build_is_not_offered_971() {
    const DATED: &str = r#"{"tag_name":"nightly","published_at":"2026-12-01T22:35:24Z",
        "body":"commit: 5ce37b62aaaabbbbccccddddeeeeffff00001111 1798000000\n\nNotes"}"#;
    let offered = |release, git, commit_unix| {
        let (api, _) = fake_github::serve("tags/nightly", "200 OK", release);
        let mut u = updater(git, 1_900_000_000, api);
        u.config.commit_unix = commit_unix;
        let info = u.check().unwrap();
        assert_eq!(info.error, None);
        assert_eq!(info.latest_version, "nightly-5ce37b62");
        info.update_available
    };
    let (before, same, after) = (1_797_999_999, 1_798_000_000, 1_798_000_001);
    assert!(!offered(DATED, "fd85eb8", Some(after)));
    // #380: a local build is still offered a newer nightly.
    assert!(offered(DATED, "fd85eb8-dirty", Some(before)));
    assert!(offered(DATED, "fd85eb8", Some(same)));
    assert!(!offered(DATED, "5ce37b6", Some(same)));
    // One of the two dates is missing: the commits alone decide.
    assert!(offered(DATED, "fd85eb8", None));
    assert!(offered(OLD_NIGHTLY, "fd85eb8", Some(after)));
    assert!(!offered(OLD_NIGHTLY, "5ce37b6", Some(after)));
}

#[test]
fn the_date_of_the_nightly_commit_stays_out_of_the_notes_971() {
    assert_eq!(
        Updater::release_notes(Some("commit: 5ce37b62 1798000000\n\n- a fix")).as_deref(),
        Some("- a fix")
    );
}

#[test]
fn no_published_stable_release_is_not_an_error_957() {
    let (api, _) = fake_github::serve("latest", "404 Not Found", "{}");
    let u = updater("5ce37b6", 0, api);
    u.set_channel(UpdateChannel::Stable);
    let info = u.check_lenient();
    assert_eq!(info.error, None);
    assert!(!info.update_available);
    assert_eq!(info.latest_version, "0.9.0");
    assert_eq!(info.channel, "stable");
}

#[test]
fn a_network_error_on_stable_is_still_an_error_957() {
    let (failing, _) = fake_github::serve("latest", "500 Internal Server Error", "{}");
    // A port that was just freed: the connection is refused.
    let port = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let refused = format!("http://{}", port.local_addr().unwrap());
    drop(port);
    for api in [failing, refused] {
        let u = updater("5ce37b6", 0, api);
        u.set_channel(UpdateChannel::Stable);
        assert!(u.check_lenient().error.is_some());
    }
}

#[test]
fn the_periodic_check_leaves_an_unknown_build_alone_957() {
    let (api, requests) = fake_github::serve("tags/nightly", "200 OK", NIGHTLY);
    let u = updater("unknown", 0, api);
    u.background_check();
    let info = u.last_check().expect("the result is kept for the API");
    assert!(!info.update_available);
    assert!(info.error.is_some());
    // The release was read, nothing was downloaded.
    assert_eq!(
        requests.lock().unwrap().as_slice(),
        ["GET /repos/mjcc30/auris/releases/tags/nightly HTTP/1.1"]
    );
}
