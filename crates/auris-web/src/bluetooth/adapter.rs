//! State of the Bluetooth adapter, read from `bluetoothctl show`, and power on.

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

fn refused(what: &str, problem: &str) -> crate::ApiError {
    err(format!("{what}: {problem}"))
}

impl BluetoothHub {
    /// Powers the adapter on (`power on`) and waits for `Powered: yes` — bluez
    /// applies the property asynchronously, so poll `show`. Never unblocks a
    /// blocked radio. No-op when bluetoothctl is absent (the caller's spawn
    /// error is the meaningful one).
    pub(super) async fn power_on(&self, what: &str) -> ApiResult<()> {
        if !self.available().await {
            return Ok(());
        }
        let _ = self.run_ctl("power on\n").await;
        let mut state = AdapterState::Unknown;
        for _ in 0..8 {
            let Ok(out) = self.run_ctl("show\n").await else {
                return Ok(()); // transient: let the real command report it
            };
            state = parse_show(&out);
            match state {
                AdapterState::On => return Ok(()),
                AdapterState::Blocked | AdapterState::Absent => break,
                AdapterState::Off | AdapterState::Unknown => {}
            }
            tokio::time::sleep(Duration::from_millis(250)).await;
        }
        Err(refused(
            what,
            state.problem().unwrap_or(
                "the Bluetooth adapter stays off after `power on`: check `bluetoothctl show`.",
            ),
        ))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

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
