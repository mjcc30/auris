//! Unit tests for app helpers, kept out of `app.rs`: this crate is a binary
//! (no lib target), so tests live in this `#[cfg(test)]` module file.

use crate::app::{persist_update_channel, stop_requested};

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

    // read the file directly: this checks what was actually written
    let raw = std::fs::read_to_string(dir.join("config.toml")).unwrap();
    assert!(
        raw.contains("update_channel = \"stable\""),
        "config.toml must contain the channel: {raw}"
    );

    std::fs::remove_dir_all(&dir).ok();
}

/// #837/#842: `stop_requested` must only ever return a real signal name.
/// Without a signal the real function keeps waiting; the cargo-mutants
/// FnValue survivors (body replaced with a string literal) return at once
/// with a placeholder, which fails the assertion below.
#[tokio::test]
async fn stop_requested_returns_a_real_signal_name_837() {
    match tokio::time::timeout(std::time::Duration::from_secs(2), stop_requested()).await {
        Err(_) => {} // still waiting for a signal: expected
        Ok(why) => assert!(
            why == "Ctrl-C" || why == "SIGTERM",
            "stop_requested returned {why:?}, not a signal name"
        ),
    }
}

/// #837/#842: on Linux, SIGTERM (systemd stop) must make `stop_requested`
/// return "SIGTERM". Also kills the FnValue body-replacement mutants.
#[cfg(target_os = "linux")]
#[tokio::test]
async fn stop_requested_returns_sigterm_on_sigterm_837() {
    // Guard: install a process-wide SIGTERM receiver BEFORE sending the
    // signal, otherwise the default action would kill the test process.
    let _guard = tokio::signal::unix::signal(tokio::signal::unix::SignalKind::terminate())
        .expect("SIGTERM receiver");
    let task = tokio::spawn(stop_requested());
    let why = tokio::time::timeout(std::time::Duration::from_secs(15), async {
        loop {
            // SAFETY: SIGTERM sent to this very process; the receiver above
            // is already registered, so the default terminate action is off.
            unsafe { libc::kill(libc::getpid(), libc::SIGTERM) };
            tokio::time::sleep(std::time::Duration::from_millis(25)).await;
            if task.is_finished() {
                break;
            }
        }
        task.await.expect("stop_requested task panicked")
    })
    .await
    .expect("stop_requested did not return on SIGTERM");
    assert_eq!(why, "SIGTERM");
}
