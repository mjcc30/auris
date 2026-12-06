//! Unit tests for app helpers, kept out of `app.rs`: this crate is a binary
//! (no lib target), so tests live in this `#[cfg(test)]` module file.

use crate::app::persist_update_channel;

#[test]
fn persist_update_channel_ecrit_dans_config_toml() {
    let nanos = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap()
        .as_nanos();
    let dir = std::env::temp_dir().join(format!("auris-app-test-{}-{nanos}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();

    // "stable" on purpose: the AppConfig default is "nightly", so a no-op
    // persist would leave "nightly" and fail this assertion.
    persist_update_channel(&dir, "stable");

    // read the file directly: AppConfig::load also applies AURIS_* env
    // overrides, which sibling tests mutate concurrently (process-wide env)
    let raw = std::fs::read_to_string(dir.join("config.toml")).unwrap();
    assert!(
        raw.contains("update_channel = \"stable\""),
        "config.toml must contain the channel: {raw}"
    );

    std::fs::remove_dir_all(&dir).ok();
}
