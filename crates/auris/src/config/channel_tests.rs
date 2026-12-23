//! Update channel of an install: the one its config.toml names, else the
//! default of the running binary (#971). They hold for both kinds of build:
//! `AURIS_DEFAULT_CHANNEL=stable cargo test -p auris channel_tests`.

use auris_updater::UpdateChannel;

use super::*;

fn dir_with(tag: &str, config: Option<&str>) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("auris-channel-{tag}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    if let Some(text) = config {
        std::fs::write(dir.join("config.toml"), text).unwrap();
    }
    dir
}

fn load(dir: &Path) -> AppConfig {
    AppConfig::load(Some(dir.to_path_buf())).unwrap()
}

#[test]
fn a_fresh_install_writes_the_channel_of_its_build() {
    let dir = dir_with("fresh", None);
    load(&dir).save().unwrap();
    let raw = std::fs::read_to_string(dir.join("config.toml")).unwrap();
    let expected = match option_env!("AURIS_DEFAULT_CHANNEL") {
        Some("stable") => "update_channel = \"stable\"",
        _ => "update_channel = \"nightly\"",
    };
    assert!(raw.contains(expected), "{raw}");
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn a_channel_named_in_the_file_is_kept() {
    for channel in ["nightly", "stable"] {
        let text = format!("update_channel = \"{channel}\"\n");
        let dir = dir_with(channel, Some(&text));
        assert_eq!(load(&dir).update_channel, channel);
        AppConfig::update(&dir, |c| c.volume = 10).unwrap();
        assert_eq!(load(&dir).update_channel, channel);
        let _ = std::fs::remove_dir_all(&dir);
    }
}

#[test]
fn a_file_without_the_key_follows_the_build() {
    // what the .deb, the .rpm, install.sh and the disk images write
    let text = "port = 3000\nauto_update = true\n";
    let dir = dir_with("no-key", Some(text));
    let channel = UpdateChannel::parse(&load(&dir).update_channel);
    assert_eq!(channel, UpdateChannel::default());
    // reading it does not choose for the owner
    let raw = std::fs::read_to_string(dir.join("config.toml")).unwrap();
    assert_eq!(raw, text);
    let _ = std::fs::remove_dir_all(&dir);
}
