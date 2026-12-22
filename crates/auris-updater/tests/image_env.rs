//! The container image marker read from the environment (#952). A test binary
//! of its own: the variable is process-wide.

use auris_updater::{UpdateChannel, Updater, UpdaterConfig};

#[test]
fn only_the_marker_set_to_1_makes_an_image() {
    let channel = || Updater::new(UpdaterConfig::default()).channel();
    // Safety: the only test of this binary.
    unsafe { std::env::remove_var("AURIS_CONTAINER_IMAGE") };
    assert_eq!(channel(), UpdateChannel::Nightly);
    unsafe { std::env::set_var("AURIS_CONTAINER_IMAGE", "0") };
    assert_eq!(channel(), UpdateChannel::Nightly);
    unsafe { std::env::set_var("AURIS_CONTAINER_IMAGE", "1") };
    assert_eq!(channel(), UpdateChannel::Stable);
}
