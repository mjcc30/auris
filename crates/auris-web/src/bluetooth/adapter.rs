//! State of the Bluetooth adapter, read from `bluetoothctl show` and
//! `/sys/class/rfkill`, and power on.

use std::path::Path;
use std::time::Duration;

use serde::Serialize;

use super::{BluetoothHub, err};
use crate::ApiResult;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum AdapterState {
    On,
    Off,
    /// Radio blocked by the system (rfkill): `power on` cannot work.
    Blocked,
    /// Radio blocked by a physical switch: `rfkill unblock` cannot lift it.
    #[serde(rename = "hard_blocked")]
    HardBlocked,
    /// No controller at all.
    Absent,
    /// `show` gave no answer, e.g. bluetoothd is not running.
    Unknown,
}

impl AdapterState {
    /// What to tell the user when Auris cannot bring the adapter up by itself.
    pub(crate) fn problem(self) -> Option<&'static str> {
        match self {
            Self::On | Self::Off => None,
            Self::Blocked => Some(
                "Bluetooth is blocked by the system. Run `sudo rfkill unblock bluetooth` once on the machine that runs Auris, then try again.",
            ),
            Self::HardBlocked => Some(
                "Bluetooth is blocked by a hardware switch or button. Turn the radio on with it on the machine that runs Auris, then try again.",
            ),
            Self::Absent => Some("No Bluetooth adapter found on the machine that runs Auris."),
            Self::Unknown => Some(
                "The Bluetooth service does not answer: check that bluetoothd is running (`systemctl status bluetooth`).",
            ),
        }
    }
}

/// Reads `show`. `PowerState` only exists in recent bluez, `Powered` everywhere.
pub(crate) fn parse_show(out: &str) -> AdapterState {
    let field = |name: &str| {
        out.lines()
            .find_map(|l| l.trim().strip_prefix(name))
            .map(str::trim)
    };
    if field("PowerState:") == Some("off-blocked") {
        AdapterState::Blocked
    } else {
        match field("Powered:") {
            Some("yes") => AdapterState::On,
            Some(_) => AdapterState::Off,
            None if out.contains("No default controller") => AdapterState::Absent,
            None => AdapterState::Unknown,
        }
    }
}

/// A Bluetooth entry of `/sys/class/rfkill`.
struct Radio {
    soft: bool,
    hard: bool,
}

/// Readable without sudo; empty where the folder does not exist.
fn bluetooth_radios(dir: &Path) -> Vec<Radio> {
    let Ok(entries) = std::fs::read_dir(dir) else {
        return Vec::new();
    };
    entries
        .flatten()
        .filter_map(|entry| {
            let read =
                |file: &str| std::fs::read_to_string(entry.path().join(file)).unwrap_or_default();
            (read("type").trim() == "bluetooth").then(|| Radio {
                soft: read("soft").trim() == "1",
                hard: read("hard").trim() == "1",
            })
        })
        .collect()
}

/// Which block to report once the adapter is known to be blocked.
fn block_kind(radios: &[Radio]) -> AdapterState {
    if radios.iter().any(|r| r.hard) {
        AdapterState::HardBlocked
    } else {
        AdapterState::Blocked
    }
}

/// What `show` says, completed by rfkill.
fn read_state(show: &str, radios: &[Radio]) -> AdapterState {
    match parse_show(show) {
        AdapterState::Blocked => block_kind(radios),
        // Without `PowerState`, `show` does not say which hciN it describes:
        // the adapter is only surely blocked when they all are.
        AdapterState::Off
            if !show.contains("PowerState:")
                && !radios.is_empty()
                && radios.iter().all(|r| r.soft || r.hard) =>
        {
            block_kind(radios)
        }
        state => state,
    }
}

fn refused(what: &str, problem: &str) -> crate::ApiError {
    err(format!("{what}: {problem}"))
}

impl BluetoothHub {
    pub(super) async fn adapter_state(&self) -> ApiResult<AdapterState> {
        let show = self.run_ctl("show\n").await?;
        Ok(read_state(&show, &bluetooth_radios(&self.rfkill_dir)))
    }

    /// Powers the adapter on (`power on`) and waits for `Powered: yes` — bluez
    /// applies the property asynchronously, so poll `show`. Never unblocks a
    /// blocked radio. No-op when bluetoothctl is absent (the caller's spawn
    /// error is the meaningful one).
    pub(super) async fn power_on(&self, what: &str) -> ApiResult<()> {
        if !self.available().await {
            return Ok(());
        }
        let reply = self.run_ctl("power on\n").await;
        let mut state = AdapterState::Unknown;
        // bluez without `PowerState` only says here that the radio is blocked
        if reply.is_ok_and(|r| r.contains("org.bluez.Error.Blocked")) {
            state = block_kind(&bluetooth_radios(&self.rfkill_dir));
        } else {
            for _ in 0..8 {
                let Ok(read) = self.adapter_state().await else {
                    return Ok(()); // transient: let the real command report it
                };
                state = read;
                match state {
                    AdapterState::On => return Ok(()),
                    AdapterState::Blocked | AdapterState::HardBlocked | AdapterState::Absent => {
                        break;
                    }
                    AdapterState::Off | AdapterState::Unknown => {}
                }
                tokio::time::sleep(Duration::from_millis(250)).await;
            }
        }
        Err(refused(
            what,
            state.problem().unwrap_or(
                "the Bluetooth adapter stays off after `power on`: check `bluetoothctl show`. If the system blocks the radio, run `sudo rfkill unblock bluetooth` on the machine that runs Auris.",
            ),
        ))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::bluetooth::parse::{clean, parse_version_line};

    /// bluez 5.82 on a Raspberry Pi, radio soft-blocked, driven through stdin
    /// (address and name replaced).
    #[test]
    fn real_blocked_show_1107() {
        let raw = concat!(
            "Waiting to connect to bluetoothd...\r\x1b[0;94m[bluetoothctl]> \x1b[0m",
            "        \x08\x08\x08\x08\x08\x08\x08\x08show\n",
            "Controller AA:BB:CC:DD:EE:FF (public)\n",
            "\tManufacturer: 0x0131 (305)\n",
            "\tVersion: 0x09 (9)\n",
            "\tName: test\n",
            "\tAlias: test\n",
            "\tClass: 0x00000000 (0)\n",
            "\tPowered: no\n",
            "\tPowerState: off-blocked\n",
            "\tDiscoverable: no\n",
            "\tPairable: no\n",
            "\tDiscovering: no\n",
            "\tRoles: central\n",
            "\tRoles: peripheral\n",
            "Advertising Features:\n",
            "\tActiveInstances: 0x00 (0)\n",
            "\x1b[0;94m[bluetoothctl]> \x1b[0m\r                           \r",
        );
        let text = clean(raw);
        assert_eq!(parse_show(&text), AdapterState::Blocked);
        // the controller's `Version:` line is not the version of bluez
        assert_eq!(parse_version_line(&text), "");
    }

    #[test]
    fn parse_show_1107() {
        let show = |lines: &str| parse_show(&format!("Controller 00:11:22:33:44:55\n{lines}"));
        assert_eq!(show("\tPowered: yes\n\tPowerState: on\n"), AdapterState::On);
        assert_eq!(
            show("\tPowered: no\n\tPowerState: off\n"),
            AdapterState::Off
        );
        assert_eq!(
            show("\tPowered: no\n\tPowerState: off-enabling\n"),
            AdapterState::Off
        );
        assert_eq!(
            show("\tPowered: no\n\tPowerState: off-blocked\n"),
            AdapterState::Blocked
        );
        // older bluez: no PowerState line
        assert_eq!(show("\tPowered: yes\n"), AdapterState::On);
        assert_eq!(show("\tPowered: no\n"), AdapterState::Off);
        assert_eq!(
            parse_show("No default controller available\n"),
            AdapterState::Absent
        );
        assert_eq!(parse_show("Invalid argument show\n"), AdapterState::Unknown);
        assert_eq!(parse_show(""), AdapterState::Unknown);
    }
}
