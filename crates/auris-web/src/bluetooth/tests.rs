//! Hub tests against a fake `bluetoothctl` (a shell script, so not on Windows).
//!
//! The fake answers like bluez 5.82 driven through a pipe: coloured prompt,
//! coloured event tags, `Invalid argument show` for `power show` (#1107).
//! Through stdin it leaves before bluez answers an action; with the command as
//! arguments it waits for the answer and exits 0 or 1.

use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use super::mock_file::write_executable_mock;
use super::{BluetoothHub, BtStatus};

pub(super) const MAC: &str = "58:4C:9A:01:02:03";
const UNBLOCK: &str = "sudo rfkill unblock bluetooth";

/// Flag files next to the script change its behaviour: `power.state`
/// (yes|no|blocked), `stuck`, `no-adapter`, `no-daemon` (stopped service: only
/// `--version` answers), `booting` (the service comes up during the first
/// script), `old-bluez` (no `PowerState` line); for actions `late`, `refuse`,
/// `silent`, `forgotten`, `slow-<MAC>`; for the devices `devices` (their list)
/// and `offline`. Received commands go to `cmds.log`, `answered` marks a
/// successful action, `pids` lists the scripts left waiting, the fake
/// `/sys/class/rfkill` is the `rfkill` folder (see `Fake::radio`).
///
/// With `--agent` alone it is a pairing session: like the real one it reads
/// commands before its agent is registered, and a pairing asked too early is
/// not bonded (`bonded` file). `never-bonds` and `crash` change the session.
const FAKE: &str = r#"#!/bin/sh
DIR=$(CDPATH= cd -- "$(dirname -- "$0")" && pwd)
ST="$DIR/power.state"
[ -f "$ST" ] || echo no > "$ST"
[ "$1" = --version ] && { echo "bluetoothctl: 5.82"; exit 0; }
pair() {
  if [ -f "$DIR/silent" ]; then echo $$ > "$DIR/pid"; exec sleep 30; fi
  [ -f "$DIR/late" ] && sleep 1
  if [ -f "$DIR/forgotten" ]; then echo "Device $1 not available"; return 1; fi
  if [ -f "$DIR/refuse" ]; then echo "Failed to pair: org.bluez.Error.Failed br-connection-page-timeout"; return 1; fi
  bonded=no; [ -f "$DIR/agent" ] && [ ! -f "$DIR/never-bonds" ] && bonded=yes
  echo $bonded > "$DIR/bonded"
  echo "Pairing successful"
  : > "$DIR/answered"
}
if [ $# = 2 ] && [ "$1" = --agent ]; then
  printf '%s\n' "$*" >> "$DIR/cmds.log"
  [ -f "$DIR/crash" ] && { echo "Failed to connect to D-Bus" >&2; exit 1; }
  rm -f "$DIR/agent"
  printf 'Waiting to connect to bluetoothd...\r'
  (sleep 0.3; : > "$DIR/agent"; printf '\r\033[KAgent registered\n') &
  while IFS= read -r line; do
    printf '%s\n' "$line" >> "$DIR/cmds.log"
    case "$line" in
      quit) break ;;
      "agent "*) [ -f "$DIR/agent" ] && echo "Agent is already registered" || echo "Failed to register agent object" ;;
      "pair "*) echo "Attempting to pair with ${line#pair }"; pair "${line#pair }" ;;
    esac
  done
  exit 0
fi
if [ $# -gt 0 ]; then
  printf '%s\n' "$*" >> "$DIR/cmds.log"
  [ "$1" = --agent ] && shift 2
  if [ -f "$DIR/silent" ] || [ -f "$DIR/no-daemon" ] || [ -f "$DIR/slow-$2" ]; then
    echo $$ > "$DIR/pid"
    exec sleep 30
  fi
  [ -f "$DIR/late" ] && sleep 1
  if [ -f "$DIR/no-adapter" ]; then echo "No default controller available"; exit 1; fi
  if [ -f "$DIR/forgotten" ]; then echo "Device $2 not available"; exit 1; fi
  if [ "$1" = power ]; then
    if [ "$(cat "$ST")" = blocked ]; then echo "Failed to set power on: org.bluez.Error.Blocked"; exit 1; fi
    if [ -f "$DIR/stuck" ]; then echo "Failed to set power on: org.bluez.Error.Failed"; exit 1; fi
    echo yes > "$ST"; echo "Changing power on succeeded"; exit 0
  fi
  if [ -f "$DIR/refuse" ]; then echo "Failed to $1: org.bluez.Error.Failed br-connection-page-timeout"; exit 1; fi
  case "$1" in
    pair) pair "$2" ;;
    connect)
      [ -f "$DIR/no-sound" ] && { echo "Failed to connect: org.bluez.Error.Failed br-connection-profile-unavailable"; exit 1; }
      echo "Connection successful" ;;
    disconnect) echo "Successful disconnected" ;;
    trust|untrust) echo "Changing $2 $1 succeeded" ;;
    remove) echo "Device has been removed" ;;
  esac
  : > "$DIR/answered"
  exit 0
fi
printf 'Waiting to connect to bluetoothd...'
if [ -f "$DIR/no-daemon" ]; then
  echo $$ >> "$DIR/pids"
  IFS= read -r line; printf '%s\n' "$line" >> "$DIR/cmds.log"
  exec sleep 30
fi
[ -f "$DIR/booting" ] && { rm "$DIR/booting"; sleep 6; }
printf '\r'
prompt() { printf '\033[0;94m[bluetoothctl]> \033[0m        \b\b\b\b\b\b\b\b%s\n' "$1"; }
while IFS= read -r line; do
  printf '%s\n' "$line" >> "$DIR/cmds.log"
  prompt "$line"
  case "$line" in
    quit) break ;;
    "power show") echo "Invalid argument show"; continue ;;
  esac
  if [ -f "$DIR/no-adapter" ]; then echo "No default controller available"; continue; fi
  case "$line" in
    show)
      printf 'Controller 00:11:22:33:44:55 (public)\n\tManufacturer: 0x0131 (305)\n\tVersion: 0x09 (9)\n\tName: test\n\tAlias: test\n\tClass: 0x00000000 (0)\n'
      case "$(cat "$ST")" in
        yes) powered=yes; state=on ;;
        blocked) powered=no; state=off-blocked ;;
        *) powered=no; state=off ;;
      esac
      printf '\tPowered: %s\n' "$powered"
      [ -f "$DIR/old-bluez" ] || printf '\tPowerState: %s\n' "$state"
      printf '\tDiscoverable: no\n\tPairable: no\n\tDiscovering: no\n\tRoles: central\n\tRoles: peripheral\nAdvertising Features:\n\tActiveInstances: 0x00 (0)\n' ;;
    "power on") [ "$(cat "$ST")" = blocked ] || [ -f "$DIR/stuck" ] || echo yes > "$ST" ;;
    # bluetoothctl has already registered its own agent
    "agent on"|default-agent) echo "Failed to register agent object" ;;
    "scan on")
      if [ "$(cat "$ST")" = yes ]; then
        echo "Discovery started"
        printf '\r\033[K[\033[0;92mNEW\033[0m] Device 58:4C:9A:01:02:03 Eris Sub 8BT\n'
        printf '\r\033[K[\033[0;93mCHG\033[0m] Device AA:BB:CC:DD:EE:FF RSSI: 0xffffffc4 (-60)\n'
      else
        echo "Failed to start discovery: org.bluez.Error.NotReady"
      fi ;;
    "scan off") echo "Discovery stopped" ;;
    devices) cat "$DIR/devices" 2>/dev/null || echo "Device 58:4C:9A:01:02:03 Eris Sub 8BT" ;;
    "info "*)
      connected=yes; [ -f "$DIR/offline" ] && connected=no
      printf 'Device %s (public)\n\tName: Eris Sub 8BT\n\tPaired: yes\n\tTrusted: yes\n\tConnected: %s\n\tUUID: Audio Sink        (0000110b-0000-1000-8000-00805f9b34fb)\n' "${line#info }" "$connected"
      [ -f "$DIR/bonded" ] && [ ! -f "$DIR/old-bluez" ] && printf '\tBonded: %s\n' "$(cat "$DIR/bonded")" ;;
    "pair "*) echo "Attempting to pair with ${line#pair }" ;;
    "connect "*) echo "Attempting to connect to ${line#connect }" ;;
  esac
done
printf '\033[0;94m[bluetoothctl]> \033[0m\r                           \r'
"#;

pub(super) struct Fake {
    pub(super) dir: PathBuf,
    bin: PathBuf,
}

impl Fake {
    /// A fresh fake whose adapter is `power` (yes|no|blocked).
    pub(super) fn new(name: &str, power: &str) -> Self {
        let dir = std::env::temp_dir().join(format!("auris-bt-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let bin = dir.join("bluetoothctl-mock");
        write_executable_mock(&bin, FAKE);
        let fake = Fake { dir, bin };
        fake.set("power.state", power);
        let _ = std::fs::remove_file(fake.dir.join("cmds.log"));
        fake
    }

    pub(super) fn set(&self, flag: &str, content: &str) {
        std::fs::write(self.dir.join(flag), content).unwrap();
    }

    /// Adds an entry to the fake `/sys/class/rfkill`.
    fn radio(&self, name: &str, kind: &str, soft: u8, hard: u8) {
        let dir = self.dir.join("rfkill").join(name);
        std::fs::create_dir_all(&dir).unwrap();
        for (file, value) in [
            ("type", kind.to_string()),
            ("soft", soft.to_string()),
            ("hard", hard.to_string()),
        ] {
            std::fs::write(dir.join(file), format!("{value}\n")).unwrap();
        }
    }

    pub(super) fn hub(&self) -> std::sync::Arc<BluetoothHub> {
        let mut hub =
            BluetoothHub::with_bin_window(self.bin.to_str().unwrap(), Duration::from_millis(50));
        std::sync::Arc::get_mut(&mut hub)
            .expect("new hub")
            .rfkill_dir = self.dir.join("rfkill");
        hub
    }

    pub(super) fn commands(&self) -> String {
        std::fs::read_to_string(self.dir.join("cmds.log")).unwrap_or_default()
    }
}

impl Drop for Fake {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.dir);
    }
}

/// The status as the API sends it.
fn json(st: &BtStatus) -> serde_json::Value {
    serde_json::to_value(st).unwrap()
}

/// `ApiError` has no `Debug`: unwrap with its message.
pub(super) fn ok(r: crate::ApiResult<BtStatus>) -> BtStatus {
    r.unwrap_or_else(|e| panic!("{}", e.0))
}

pub(super) fn message(r: crate::ApiResult<BtStatus>) -> String {
    r.map(|_| ())
        .expect_err("the action must be refused")
        .0
        .to_string()
}

#[tokio::test]
async fn hub_avec_mock_bluetoothctl_34() {
    let fake = Fake::new("hub", "yes");
    let hub = fake.hub();
    let st = hub.refresh().await;
    assert!(st.available, "{:?}", st.error);
    assert_eq!(st.devices.len(), 1);
    assert_eq!(st.devices[0].name, "Eris Sub 8BT");
    assert!(st.devices[0].audio && st.devices[0].connected && st.devices[0].trusted);
    assert!(hub.connect(MAC).await.is_ok());
    assert!(hub.pair(MAC).await.is_ok());
    assert!(hub.connect("nope").await.is_err());
}

#[tokio::test]
async fn version_without_terminal_codes_1107() {
    let fake = Fake::new("version", "yes");
    assert_eq!(fake.hub().refresh().await.version, "5.82");
}

#[tokio::test]
async fn powered_adapter_is_on_1107() {
    let fake = Fake::new("on", "yes");
    let st = fake.hub().refresh().await;
    assert!(st.adapter_on, "{:?}", st.error);
    assert_eq!(json(&st)["adapter_state"], "on");
    assert_eq!(st.error, None);
}

#[tokio::test]
async fn blocked_adapter_says_how_to_unblock_1107() {
    let fake = Fake::new("blocked", "blocked");
    let hub = fake.hub();
    let st = hub.refresh().await;
    assert!(!st.adapter_on);
    assert_eq!(json(&st)["adapter_state"], "blocked");
    assert!(
        st.error.as_deref().is_some_and(|e| e.contains(UNBLOCK)),
        "{:?}",
        st.error
    );
    for (what, refused) in refusals(&hub).await {
        assert!(refused.contains(UNBLOCK), "{refused}");
        assert!(refused.starts_with(what), "{refused}");
    }
    assert!(!fake.commands().contains("scan on"));
}

/// The refusals of scan, pair and connect, with the English prefix of each.
async fn refusals(hub: &BluetoothHub) -> [(&'static str, String); 3] {
    [
        ("scan: ", message(hub.scan(true).await)),
        ("pair ", message(hub.pair(MAC).await)),
        ("connect ", message(hub.connect(MAC).await)),
    ]
}

#[tokio::test]
async fn blocked_radio_on_old_bluez_is_refused_with_the_command_1107() {
    // no `PowerState` line and no rfkill folder: only `power on` tells
    let fake = Fake::new("old-blocked", "blocked");
    fake.set("old-bluez", "");
    let hub = fake.hub();
    assert_eq!(json(&hub.refresh().await)["adapter_state"], "off");
    for (_, refused) in refusals(&hub).await {
        assert!(refused.contains("is blocked by the system"), "{refused}");
        assert!(refused.contains(UNBLOCK), "{refused}");
    }
}

#[tokio::test]
async fn old_bluez_reads_the_soft_block_from_rfkill_1107() {
    // as measured on a Raspberry Pi
    let fake = Fake::new("rfkill", "blocked");
    fake.set("old-bluez", "");
    fake.radio("rfkill0", "bluetooth", 1, 0);
    fake.radio("rfkill1", "wlan", 0, 0);
    let st = fake.hub().refresh().await;
    assert_eq!(json(&st)["adapter_state"], "blocked");
    assert!(
        st.error.as_deref().is_some_and(|e| e.contains(UNBLOCK)),
        "{:?}",
        st.error
    );
}

#[tokio::test]
async fn hard_block_does_not_promise_unblock_1107() {
    for (name, old) in [("hard", false), ("hard-old", true)] {
        let fake = Fake::new(name, "blocked");
        if old {
            fake.set("old-bluez", "");
        }
        fake.radio("rfkill0", "bluetooth", 0, 1);
        let hub = fake.hub();
        let st = hub.refresh().await;
        assert_eq!(json(&st)["adapter_state"], "hard_blocked", "old: {old}");
        let mut messages = vec![st.error.expect("a reason")];
        messages.extend(refusals(&hub).await.map(|(_, refused)| refused));
        for m in messages {
            assert!(m.contains("switch"), "{m}");
            assert!(!m.contains("rfkill unblock bluetooth"), "{m}");
        }
    }
}

#[tokio::test]
async fn one_of_two_adapters_blocked_is_not_blocked_1107() {
    // `show` does not say which hciN it describes
    let fake = Fake::new("two", "no");
    fake.set("old-bluez", "");
    fake.radio("rfkill0", "bluetooth", 1, 0);
    fake.radio("rfkill1", "bluetooth", 0, 0);
    assert_eq!(json(&fake.hub().refresh().await)["adapter_state"], "off");
}

#[tokio::test]
async fn blocked_wifi_says_nothing_about_bluetooth_1107() {
    let fake = Fake::new("wlan", "no");
    fake.set("old-bluez", "");
    fake.radio("rfkill0", "wlan", 1, 1);
    assert_eq!(json(&fake.hub().refresh().await)["adapter_state"], "off");
}

#[tokio::test]
async fn missing_adapter_is_absent_1107() {
    let fake = Fake::new("absent", "no");
    fake.set("no-adapter", "");
    let hub = fake.hub();
    let st = hub.refresh().await;
    assert_eq!(json(&st)["adapter_state"], "absent");
    assert!(st.error.is_some());
    let refused = message(hub.scan(true).await);
    assert!(refused.contains("No Bluetooth adapter"), "{refused}");
}

#[tokio::test]
async fn silent_bluetoothd_is_unknown_1107() {
    let fake = Fake::new("daemon", "no");
    fake.set("no-daemon", "");
    let hub = fake.hub();
    let started = Instant::now();
    // two open cards at once
    let (st, other) = tokio::join!(hub.refresh(), hub.refresh());
    assert!(started.elapsed() < Duration::from_secs(10));
    for st in [st, other] {
        assert!(st.available, "bluez is installed: {:?}", st.error);
        assert_eq!(st.version, "5.82");
        assert_eq!(json(&st)["adapter_state"], "unknown");
        assert!(
            st.error
                .as_deref()
                .is_some_and(|e| e.contains("does not answer") && e.contains("bluetoothd")),
            "{:?}",
            st.error
        );
    }
    // nothing asked after `show`
    assert_eq!(fake.commands(), "show\nshow\n");
    if cfg!(target_os = "linux") {
        let pids = std::fs::read_to_string(fake.dir.join("pids")).unwrap();
        let left = || {
            pids.lines()
                .any(|p| Path::new(&format!("/proc/{p}")).exists())
        };
        for _ in 0..100 {
            if !left() {
                return;
            }
            tokio::time::sleep(Duration::from_millis(20)).await;
        }
        panic!("bluetoothctl left behind: {pids}");
    }
}

#[tokio::test]
async fn bluez_without_power_state_line_1107() {
    let fake = Fake::new("old", "no");
    fake.set("old-bluez", "");
    let hub = fake.hub();
    assert_eq!(json(&hub.refresh().await)["adapter_state"], "off");
    fake.set("power.state", "yes");
    assert_eq!(json(&hub.refresh().await)["adapter_state"], "on");
}

#[tokio::test]
async fn scan_allume_adaptateur_avant_scan_542() {
    // adapter starts OFF (RPi fresh boot)
    let fake = Fake::new("off", "no");
    let hub = fake.hub();
    let st = hub.refresh().await;
    assert!(!st.adapter_on, "mock must start powered off");
    assert_eq!(json(&st)["adapter_state"], "off");
    assert_eq!(st.error, None);
    // scan must power the adapter on first, then discover
    let st = ok(hub.scan(true).await);
    assert!(
        st.adapter_on,
        "scan must power the adapter on: {:?}",
        st.error
    );
    let log = fake.commands();
    let i_on = log.find("power on").expect("power on sent");
    let i_scan = log.find("scan on").expect("scan on sent");
    assert!(i_on < i_scan, "power on must precede scan on:\n{log}");
    // pair also powers the adapter on (reset state to off first)
    fake.set("power.state", "no");
    std::fs::remove_file(fake.dir.join("cmds.log")).unwrap();
    ok(hub.pair(MAC).await);
    let log = fake.commands();
    let i_on = log.find("power on").expect("power on sent");
    let i_pair = log.find("pair 58:4C:9A:01:02:03").expect("pair sent");
    assert!(i_on < i_pair, "power on must precede pair:\n{log}");
}

#[tokio::test]
async fn scan_reads_coloured_events_1107() {
    let fake = Fake::new("events", "yes");
    let st = ok(fake.hub().scan(true).await);
    let found: Vec<(&str, &str)> = st
        .found
        .iter()
        .map(|d| (d.mac.as_str(), d.name.as_str()))
        .collect();
    // a property change is not a name
    assert_eq!(
        found,
        [(MAC, "Eris Sub 8BT"), ("AA:BB:CC:DD:EE:FF", "")],
        "{:?}",
        st.log
    );
}

#[tokio::test]
async fn scan_ignore_erreur_enregistrement_agent_542() {
    // even with the adapter on, "Failed to register agent object" (the fake
    // always answers it to `agent on`) must not fail the scan — the agent is
    // only needed for pairing, not discovery
    let fake = Fake::new("agent", "yes");
    let st = ok(fake.hub().scan(true).await);
    assert!(
        st.found.iter().any(|d| d.name == "Eris Sub 8BT"),
        "{:?}",
        st.found
    );
}

#[tokio::test]
async fn scan_erreur_claire_si_power_on_bloque_542() {
    let fake = Fake::new("stuck", "no");
    fake.set("stuck", ""); // power on has no effect
    let refused = message(fake.hub().scan(true).await);
    assert!(refused.contains("stays off"), "{refused}");
    assert!(refused.contains(UNBLOCK), "{refused}");
    assert!(!refused.starts_with("autre:"), "{refused}");
}
