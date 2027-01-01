//! Hub tests against a fake `bluetoothctl` (a shell script, so not on Windows).

use std::time::Duration;

use super::BluetoothHub;

#[cfg(not(windows))]
#[tokio::test]
async fn hub_avec_mock_bluetoothctl_34() {
    let dir = std::env::temp_dir().join(format!("auris-bt-mock-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let bin = dir.join("bluetoothctl-mock");
    let script = "#!/bin/sh
while IFS= read -r line; do
  case \"$line\" in
    version*) echo \"bluetoothctl: 5.66\" ;;
    \"power show\") printf 'Controller 00:11:22:33:44:55 (public)\n\tPowered: yes\n' ;;
    devices) printf 'Device 58:4C:9A:01:02:03 Eris Sub 8BT\n' ;;
    \"info \"*) printf 'Device 58:4C:9A:01:02:03 (public)\n\tName: Eris Sub 8BT\n\tPaired: yes\n\tTrusted: yes\n\tConnected: yes\n\tUUID: Audio Sink        (0000110b-0000-1000-8000-00805f9b34fb)\n' ;;
    \"connect \"*) printf '[CHG] Device 58:4C:9A:01:02:03 Connected: yes\nConnection: Successful\n' ;;
    \"pair \"*) printf 'Pairing successful\n' ;;
    *) : ;;
  esac
done
";
    write_executable_mock(&bin, script);
    let hub = BluetoothHub::with_bin(bin.to_str().unwrap());
    let st = hub.refresh().await;
    assert!(st.available, "{:?}", st.error);
    assert_eq!(st.version, "5.66");
    assert!(st.adapter_on);
    assert_eq!(st.devices.len(), 1);
    assert_eq!(st.devices[0].name, "Eris Sub 8BT");
    assert!(st.devices[0].audio && st.devices[0].connected && st.devices[0].trusted);
    assert!(hub.connect("58:4C:9A:01:02:03").await.is_ok());
    assert!(hub.pair("58:4C:9A:01:02:03").await.is_ok());
    assert!(hub.connect("nope").await.is_err());
    let _ = std::fs::remove_dir_all(&dir);
}

/// Writes `script` to `bin` as an executable mock. The content goes to a
/// unique temporary name, is fsynced and closed BEFORE being renamed into
/// place, and the rename is followed by an exec probe with retries: on
/// overlayfs (ubuntu CI runner) a just-renamed file can still report
/// ETXTBSY ("Text file busy", os error 26) under parallel test load
/// (#542/#549 CI flakes).
#[cfg(not(windows))]
fn write_executable_mock(bin: &std::path::Path, script: &str) {
    use std::io::Write as _;
    use std::sync::atomic::{AtomicUsize, Ordering};
    static SEQ: AtomicUsize = AtomicUsize::new(0);
    let tmp = bin.with_extension(format!(
        "tmp-{}-{}",
        std::process::id(),
        SEQ.fetch_add(1, Ordering::Relaxed)
    ));
    // write + fsync + close BEFORE the rename, and chmod the temp file
    {
        let mut f = std::fs::File::create(&tmp).unwrap();
        f.write_all(script.as_bytes()).unwrap();
        f.sync_all().unwrap();
    }
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(&tmp, std::fs::Permissions::from_mode(0o755)).unwrap();
    }
    std::fs::rename(&tmp, bin).unwrap();
    // exec probe: ETXTBSY right after close+rename is a transient overlayfs
    // state under load — retry until the kernel releases the inode (#549)
    let mut last = None;
    for _ in 0..100 {
        match std::process::Command::new(bin).output() {
            Ok(_) => return,
            Err(e) if e.raw_os_error() == Some(26) => {
                last = Some(e);
                std::thread::sleep(std::time::Duration::from_millis(10));
            }
            Err(e) => panic!("mock {bin:?} not executable: {e}"),
        }
    }
    panic!(
        "mock {bin:?} still ETXTBSY after 100 tries: {}",
        last.unwrap()
    );
}

#[cfg(not(windows))]
fn write_stateful_mock(dir: &std::path::Path) -> std::path::PathBuf {
    std::fs::create_dir_all(dir).unwrap();
    let bin = dir.join("bluetoothctl-mock");
    // Stateful mock: power state in $DIR/power.state, received commands in
    // $DIR/cmds.log; $DIR/stuck = `power on` has no effect,
    // $DIR/agent-broken = agent registration always fails.
    let script = r#"#!/bin/sh
DIR=$(CDPATH= cd -- "$(dirname -- "$0")" && pwd)
ST="$DIR/power.state"
LOG="$DIR/cmds.log"
[ -f "$ST" ] || echo no > "$ST"
while IFS= read -r line; do
  printf '%s\n' "$line" >> "$LOG"
  case "$line" in
    version*) echo "bluetoothctl: 5.66" ;;
    "power show")
      if [ "$(cat "$ST")" = yes ]; then
        printf 'Controller 00:11:22:33:44:55 (public)\n\tPowered: yes\n'
      else
        printf 'Controller 00:11:22:33:44:55 (public)\n\tPowered: no\n'
      fi ;;
    "power on")
      if [ -f "$DIR/stuck" ]; then
        echo "Failed to change power on: org.bluez.Error.Failed"
      else
        echo yes > "$ST"
        echo "Changing power on succeeded"
      fi ;;
    "power off") echo no > "$ST"; echo "Changing power off succeeded" ;;
    "agent on"|default-agent)
      if [ -f "$DIR/agent-broken" ] || [ "$(cat "$ST")" != yes ]; then
        echo "Failed to register agent object"
      elif [ "$line" = "agent on" ]; then
        echo "Agent registered"
      else
        echo "Default agent request successful"
      fi ;;
    "scan on")
      if [ "$(cat "$ST")" = yes ]; then
        printf '[NEW] Device 58:4C:9A:01:02:03 Eris Sub 8BT\nDiscovery started\n'
      else
        echo "Failed to start discovery: org.bluez.Error.Failed"
      fi ;;
    "scan off") echo "Discovery stopped" ;;
    devices) printf 'Device 58:4C:9A:01:02:03 Eris Sub 8BT\n' ;;
    "info "*) printf 'Device 58:4C:9A:01:02:03 (public)\n\tName: Eris Sub 8BT\n\tPaired: yes\n\tTrusted: yes\n\tConnected: no\n\tUUID: Audio Sink        (0000110b-0000-1000-8000-00805f9b34fb)\n' ;;
    "pair "*)
      if [ "$(cat "$ST")" = yes ]; then echo "Pairing successful"; else echo "Failed to pair: org.bluez.Error.Failed"; fi ;;
    "connect "*) echo "Connection: Successful" ;;
    quit) break ;;
    *) : ;;
  esac
done
"#;
    write_executable_mock(&bin, script);
    bin
}

#[cfg(not(windows))]
#[test]
fn mock_executable_sans_etxtbsy_549() {
    // write+rename+exec in a tight loop: on overlayfs a still-closing
    // write FD makes spawn fail with ETXTBSY ("Text file busy") — the
    // sync_all-before-rename in write_executable_mock prevents it (#549).
    let dir = std::env::temp_dir().join(format!("auris-bt-etxtbsy-{}-549", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let bin = dir.join("bluetoothctl-mock");
    for _ in 0..20 {
        write_executable_mock(
            &bin,
            "#!/bin/sh
echo ok
",
        );
        let out = std::process::Command::new(&bin)
            .output()
            .unwrap_or_else(|e| panic!("spawn du mock: {e}"));
        assert_eq!(String::from_utf8_lossy(&out.stdout).trim(), "ok");
    }
    let _ = std::fs::remove_dir_all(&dir);
}

#[cfg(not(windows))]
#[tokio::test]
async fn scan_allume_adaptateur_avant_scan_542() {
    let dir = std::env::temp_dir().join(format!("auris-bt-off-{}-542", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    let bin = write_stateful_mock(&dir);
    let hub = BluetoothHub::with_bin_window(bin.to_str().unwrap(), Duration::from_millis(50));
    // adapter starts OFF (RPi fresh boot)
    let st = hub.refresh().await;
    assert!(st.available, "{:?}", st.error);
    assert!(!st.adapter_on, "mock must start powered off");
    // scan must power the adapter on first, then discover
    // unwrap_or_else: ApiError has no Debug impl (Display only, via AurisError)
    let st = hub
        .scan(true)
        .await
        .unwrap_or_else(|e| panic!("scan must succeed once powered on: {}", e.0));
    assert!(
        st.adapter_on,
        "scan must power the adapter on: {:?}",
        st.error
    );
    assert!(
        st.found.iter().any(|d| d.name == "Eris Sub 8BT"),
        "found: {:?}",
        st.found
    );
    let log = std::fs::read_to_string(dir.join("cmds.log")).unwrap();
    let i_on = log.find("power on").expect("power on sent");
    let i_scan = log.find("scan on").expect("scan on sent");
    assert!(i_on < i_scan, "power on must precede scan on:\n{log}");
    // pair also powers the adapter on (reset state to off first)
    std::fs::write(dir.join("power.state"), "no").unwrap();
    std::fs::remove_file(dir.join("cmds.log")).unwrap();
    assert!(hub.pair("58:4C:9A:01:02:03").await.is_ok());
    let log = std::fs::read_to_string(dir.join("cmds.log")).unwrap();
    let i_on = log.find("power on").expect("power on sent");
    let i_pair = log.find("pair 58:4C:9A:01:02:03").expect("pair sent");
    assert!(i_on < i_pair, "power on must precede pair:\n{log}");
    let _ = std::fs::remove_dir_all(&dir);
}

#[cfg(not(windows))]
#[tokio::test]
async fn scan_ignore_erreur_enregistrement_agent_542() {
    // even with the adapter on, "Failed to register agent object" (another
    // client holding the agent slot) must not fail the scan — the agent is
    // only needed for pairing, not discovery
    let dir = std::env::temp_dir().join(format!("auris-bt-agent-{}-542", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    let bin = write_stateful_mock(&dir);
    std::fs::write(dir.join("power.state"), "yes").unwrap();
    std::fs::write(dir.join("agent-broken"), "").unwrap();
    let hub = BluetoothHub::with_bin_window(bin.to_str().unwrap(), Duration::from_millis(50));
    let st = hub
        .scan(true)
        .await
        .unwrap_or_else(|e| panic!("scan must ignore agent registration errors: {}", e.0));
    assert!(
        st.found.iter().any(|d| d.name == "Eris Sub 8BT"),
        "{:?}",
        st.found
    );
    let _ = std::fs::remove_dir_all(&dir);
}

#[cfg(not(windows))]
#[tokio::test]
async fn scan_erreur_claire_si_power_on_bloque_542() {
    let dir = std::env::temp_dir().join(format!("auris-bt-stuck-{}-542", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    let bin = write_stateful_mock(&dir);
    std::fs::write(dir.join("stuck"), "").unwrap(); // power on has no effect
    let hub = BluetoothHub::with_bin_window(bin.to_str().unwrap(), Duration::from_millis(50));
    let e = hub
        .scan(true)
        .await
        .expect_err("scan must fail when the adapter cannot be powered on");
    let msg = e.0.to_string(); // ApiError: no Debug, Display via AurisError
    assert!(msg.contains("adaptateur"), "{msg}");
    let _ = std::fs::remove_dir_all(&dir);
}
