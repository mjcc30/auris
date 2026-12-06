//! Tests for `UpdateInfo` (update-check payload), including the #309 error
//! path: a failed check must still serialize to a well-formed object so the
//! UI never renders "vundefined".

use auris_core::UpdateInfo;

#[test]
fn errored_a_les_bons_champs() {
    let i = UpdateInfo::errored("0.9.0", "nightly", "boom reseau");
    assert_eq!(i.current_version, "0.9.0");
    assert_eq!(i.channel, "nightly");
    assert_eq!(i.error.as_deref(), Some("boom reseau"));
    assert_eq!(i.latest_version, "");
    assert!(!i.update_available);
    assert_eq!(i.release_url, None);
}

#[test]
fn errored_serialise_error_et_canal() {
    let i = UpdateInfo::errored("0.9.0", "stable", "HTTP 404");
    let v = serde_json::to_value(&i).unwrap();
    assert_eq!(v["error"], "HTTP 404");
    assert_eq!(v["channel"], "stable");
    assert_eq!(v["update_available"], false);
}

#[test]
fn error_none_non_serialise() {
    let mut i = UpdateInfo::errored("0.9.0", "stable", "x");
    i.error = None;
    let s = serde_json::to_string(&i).unwrap();
    assert!(
        !s.contains("\"error\""),
        "error must be skipped when None: {s}"
    );
}

#[test]
fn deserialise_sans_canal_ni_erreur() {
    // payload from an older server: channel defaults to "stable", error to None
    let json = r#"{"current_version":"0.9.0","latest_version":"v1.0.0","update_available":true,"release_url":null,"checked_at":1}"#;
    let i: UpdateInfo = serde_json::from_str(json).unwrap();
    assert_eq!(i.channel, "stable");
    assert_eq!(i.error, None);
}
