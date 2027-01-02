//! Bluetooth audio output ("Wireless Output Manager" equivalent) — #34.
//!
//! Management (scan / pair / trust / connect / disconnect / remove) is delegated
//! to the BlueZ `bluetoothctl` CLI, driven as a child process with a scripted
//! stdin — same pattern as librespot (#24). Actions (pair, connect…) are given
//! as arguments instead, so that it waits for the answer (#1107). The binary is
//! overridable via `AURIS_BLUETOOTHCTL_BIN` (mock in tests). When it is absent
//! (e.g. Windows), the API still answers with `available: false`: pairing is
//! then done in the OS settings and connected Bluetooth devices appear as
//! regular audio outputs (`is_bluetooth` in `GET /api/audio/devices`).
//!
//! The audio itself flows through the system sound server: a connected A2DP
//! device shows up as a cpal device named `bluez_output.<MAC>.a2dp_sink`
//! (Linux) or as a WASAPI endpoint (Windows). `POST /api/bluetooth/output`
//! maps the chosen MAC to that output and selects it on the engine.

use std::path::PathBuf;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use futures_util::future::join_all;
use serde::{Deserialize, Serialize};
use tokio::io::AsyncWriteExt;

use auris_core::{MutexExt, OutputMode, PlayerState, RwLockExt};

use crate::{ApiResult, AppState, contain::OnDrop};

#[cfg(all(test, not(windows)))]
mod action_tests;
mod adapter;
mod ctl;
#[cfg(all(test, not(windows)))]
mod mock_file;
mod parse;
mod routes;
#[cfg(all(test, not(windows)))]
mod tests;

pub use adapter::AdapterState;
use ctl::output_text;
use parse::{
    ctl_failed, parse_devices, parse_found, parse_info, parse_mac, resolve_output_name,
    strip_agent_errors,
};
pub(crate) use routes::router;

fn err(msg: impl Into<String>) -> crate::ApiError {
    crate::ApiError(auris_core::AurisError::Bluetooth(msg.into()))
}

const LOG_TAIL: usize = 200;
const CTL_TIMEOUT_SECS: u64 = 20;
/// `show` answers in under 0.3 s on real machines; silent means no bluetoothd.
const SHOW_LIMIT: Duration = Duration::from_secs(5);
/// bluez itself gives up on a pairing or a connection after about 30 s.
const ACTION_LIMIT_SECS: u64 = 45;
/// Default scan window when `POST /api/bluetooth/scan {"on": true}`.
const SCAN_WINDOW_SECS: u64 = 8;
const FORGOTTEN: &str =
    "the system no longer knows this device. Put it in pairing mode, then search again.";
const NOT_BONDED: &str = "the device was paired but will be forgotten as soon as it disconnects. Put it in pairing mode, then try again.";
const NO_SOUND_PROGRAM: &str = "this machine has no program that sends sound to a Bluetooth device (PipeWire, PulseAudio or BlueALSA).";

/// A Bluetooth device as seen by BlueZ (`bluetoothctl devices` + `info`).
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct BtDevice {
    pub mac: String,
    #[serde(default)]
    pub name: String,
    #[serde(default)]
    pub paired: bool,
    #[serde(default)]
    pub trusted: bool,
    #[serde(default)]
    pub connected: bool,
    /// Exposes an A2DP audio profile (`Audio Sink` UUID 0000110b-...).
    #[serde(default)]
    pub audio: bool,
    /// cpal/ALSA output name when connected (`bluez_output.<MAC>.a2dp_sink`).
    #[serde(default)]
    pub output_name: Option<String>,
}

/// A Bluetooth audio output currently visible to cpal (connected A2DP device).
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct BtOutput {
    /// cpal device name.
    pub name: String,
    /// MAC recovered from a `bluez_output.<MAC>` name, if any.
    pub mac: Option<String>,
    pub is_default: bool,
}

/// State exposed to the UI (polling `GET /api/bluetooth/status`).
#[derive(Debug, Clone, Serialize)]
pub struct BtStatus {
    /// `bluetoothctl` present and responding (Linux/BlueZ management).
    pub available: bool,
    pub version: String,
    /// "bluetoothctl" (Linux), "os" (Windows: pairing in the OS settings), "none".
    pub management: String,
    pub os: String,
    pub adapter_on: bool,
    /// Why `adapter_on` is false (#1107).
    pub adapter_state: AdapterState,
    pub scanning: bool,
    /// Devices bluez knows: ours (`paired`) and some only seen nearby.
    pub devices: Vec<BtDevice>,
    /// Devices seen during the last scan.
    pub found: Vec<BtDevice>,
    /// Bluetooth audio outputs currently visible to cpal.
    pub bt_outputs: Vec<BtOutput>,
    pub log: Vec<String>,
    pub error: Option<String>,
}

#[derive(Default)]
struct Inner {
    status: Option<BtStatus>,
    found: Vec<BtDevice>,
    scanning: bool,
}

/// Bluetooth hub (#34): drives `bluetoothctl` and maps devices to audio outputs.
pub struct BluetoothHub {
    inner: Mutex<Inner>,
    /// bluetoothctl binary (env `AURIS_BLUETOOTHCTL_BIN` or "bluetoothctl").
    bin: String,
    /// How long `scan on` stays active (tests shrink it).
    scan_window: Duration,
    /// Where the kernel lists the radios (tests point it elsewhere).
    rfkill_dir: PathBuf,
    /// How long an action may wait for bluez (tests shrink it).
    action_limit: Duration,
}

fn push_log(log: &mut Vec<String>, line: String) {
    log.push(line);
    let len = log.len();
    if len > LOG_TAIL {
        log.drain(..len - LOG_TAIL);
    }
}

impl BluetoothHub {
    pub fn new() -> Arc<Self> {
        let bin = std::env::var("AURIS_BLUETOOTHCTL_BIN")
            .ok()
            .filter(|b| !b.trim().is_empty())
            .unwrap_or_else(|| "bluetoothctl".to_string());
        Self::with_bin(&bin)
    }

    /// Hub with an explicit binary path (tests: mock bluetoothctl).
    pub fn with_bin(bin: &str) -> Arc<Self> {
        Self::with_bin_window(bin, Duration::from_secs(SCAN_WINDOW_SECS))
    }

    /// Hub with an explicit binary path and scan window (tests: mock bluetoothctl).
    pub fn with_bin_window(bin: &str, scan_window: Duration) -> Arc<Self> {
        Arc::new(BluetoothHub {
            inner: Mutex::new(Inner::default()),
            bin: bin.to_string(),
            scan_window,
            rfkill_dir: PathBuf::from("/sys/class/rfkill"),
            action_limit: Duration::from_secs(ACTION_LIMIT_SECS),
        })
    }

    fn os_name() -> &'static str {
        if cfg!(windows) {
            "windows"
        } else if cfg!(target_os = "linux") {
            "linux"
        } else if cfg!(target_os = "macos") {
            "macos"
        } else {
            "other"
        }
    }

    fn management(available: bool) -> String {
        if available {
            "bluetoothctl".to_string()
        } else if cfg!(windows) {
            "os".to_string()
        } else {
            "none".to_string()
        }
    }

    /// Fresh status: probe + adapter power + known devices (BlueZ side).
    /// `bt_outputs` is filled by the handler from the injectable device lister.
    pub async fn refresh(&self) -> BtStatus {
        let os = Self::os_name().to_string();
        let probe = self.version().await;
        let (available, version) = match &probe {
            Ok(v) => (true, v.clone()),
            Err(_) => (false, String::new()),
        };
        // NB: read both fields under ONE lock — separate `lock()` calls inside
        // a struct literal would deadlock (temporary guard lives until the
        // end of the whole `let` statement).
        let (scanning, found) = {
            let inner = self.inner.lock_or_recover();
            (inner.scanning, inner.found.clone())
        };
        let mut st = BtStatus {
            available,
            version,
            management: Self::management(available),
            os,
            adapter_on: false,
            adapter_state: AdapterState::Unknown,
            scanning,
            devices: Vec::new(),
            found,
            bt_outputs: Vec::new(),
            log: Vec::new(),
            error: None,
        };
        if let Err(e) = &probe {
            st.error = Some(e.to_string());
            push_log(&mut st.log, st.error.clone().unwrap());
        }
        if available {
            if let Ok(state) = self.adapter_state().await {
                st.adapter_state = state;
                st.adapter_on = state == AdapterState::On;
            }
            if let Some(problem) = st.adapter_state.problem() {
                st.error = Some(problem.to_string());
                push_log(&mut st.log, problem.to_string());
            }
            // a service that does not answer `show` would not answer these
            if st.adapter_state != AdapterState::Unknown
                && let Ok(d) = self.run_ctl("devices\n").await
            {
                for (mac, name) in parse_devices(&d) {
                    let mut dev = match self.run_ctl(&format!("info {mac}\n")).await {
                        Ok(info) => parse_info(&info, &mac),
                        Err(_) => BtDevice {
                            mac: mac.clone(),
                            name: name.clone(),
                            ..Default::default()
                        },
                    };
                    if dev.name.is_empty() {
                        dev.name = name;
                    }
                    st.devices.push(dev);
                }
            }
        }
        {
            let mut inner = self.inner.lock_or_recover();
            inner.status = Some(st.clone());
        }
        st
    }

    /// One-shot scan: `scan on`, listen for `SCAN_WINDOW_SECS`, then `scan off`.
    pub async fn scan(&self, on: bool) -> ApiResult<BtStatus> {
        if !on {
            let _ = self.script("scan off\n", SHOW_LIMIT).await;
            self.inner.lock_or_recover().scanning = false;
            return Ok(self.refresh().await);
        }
        // the adapter may be off (fresh boot): power it on before scanning,
        // otherwise bluez fails agent registration / discovery (#542)
        self.power_on("scan").await?;
        self.inner.lock_or_recover().scanning = true;
        let scanning = OnDrop(|| self.inner.lock_or_recover().scanning = false);
        let mut child = self.command().spawn().map_err(|e| self.cannot_run(e))?;
        {
            let mut stdin = child.stdin.take().unwrap();
            stdin
                .write_all(b"agent on\ndefault-agent\nscan on\n")
                .await
                .map_err(|e| err(format!("bluetoothctl stdin: {e}")))?;
            // keep stdin open (and the scan running) during the window
            tokio::time::sleep(self.scan_window).await;
            let _ = stdin.write_all(b"scan off\nquit\n").await;
            let _ = stdin.shutdown().await;
        }
        let waited = tokio::time::timeout(
            self.scan_window + Duration::from_secs(CTL_TIMEOUT_SECS),
            child.wait_with_output(),
        )
        .await
        .map_err(|_| err("bluetoothctl scan: timeout"))?
        .map_err(|e| err(format!("bluetoothctl scan: {e}")))?;
        let text = output_text(&waited);
        // agent registration errors are not fatal for discovery (#542): the
        // agent only serves pairing, another client may already hold the slot
        if let Some(f) = ctl_failed(&strip_agent_errors(&text)) {
            return Err(err(format!("scan: {f}")));
        }
        let found: Vec<BtDevice> = parse_found(&text)
            .into_iter()
            .map(|(mac, name)| BtDevice {
                mac,
                name,
                ..Default::default()
            })
            .collect();
        self.inner.lock_or_recover().found = found;
        drop(scanning);
        Ok(self.refresh().await)
    }

    /// The address written again from its numbers: none of the text received
    /// reaches the command line.
    fn check_mac(mac: &str) -> ApiResult<String> {
        let Some(bytes) = parse_mac(mac) else {
            return Err(err(format!(
                "invalid MAC address `{mac}` (expected AA:BB:CC:DD:EE:FF)"
            )));
        };
        Ok(bytes.map(|b| format!("{b:02X}")).join(":"))
    }

    /// One action, then the fresh status.
    async fn ctl_simple(
        &self,
        verb: &[&'static str],
        mac: &str,
        what: String,
    ) -> ApiResult<BtStatus> {
        let answer = self.act(verb, Some(mac)).await?;
        self.answered(answer, &what).await
    }

    /// The fresh status, or why the action failed in words for the user.
    async fn answered(&self, answer: Result<(), String>, what: &str) -> ApiResult<BtStatus> {
        if let Err(line) = answer {
            let why = if line.contains("not available") {
                FORGOTTEN.to_string()
            } else if line.contains("br-connection-profile-unavailable") {
                format!("{NO_SOUND_PROGRAM} [{line}]")
            } else {
                line
            };
            return Err(err(format!("{what}: {why}")));
        }
        Ok(self.refresh().await)
    }

    pub async fn pair(&self, mac: &str) -> ApiResult<BtStatus> {
        let m = Self::check_mac(mac)?;
        let what = format!("pair {m}");
        self.power_on(&what).await?;
        let answer = self.pair_session(&m).await?;
        // no `Bonded` line (older bluez) counts as bonded
        if answer.is_ok()
            && let Ok(info) = self.run_ctl(&format!("info {m}\n")).await
            && info.lines().any(|l| l.trim() == "Bonded: no")
        {
            return Err(err(format!("{what}: {NOT_BONDED}")));
        }
        self.answered(answer, &what).await
    }

    pub async fn connect(&self, mac: &str) -> ApiResult<BtStatus> {
        let m = Self::check_mac(mac)?;
        self.power_on(&format!("connect {m}")).await?;
        self.ctl_simple(&["connect"], &m, format!("connect {m}"))
            .await
    }

    pub async fn disconnect(&self, mac: &str) -> ApiResult<BtStatus> {
        let m = Self::check_mac(mac)?;
        self.ctl_simple(&["disconnect"], &m, format!("disconnect {m}"))
            .await
    }

    pub async fn trust(&self, mac: &str, trusted: bool) -> ApiResult<BtStatus> {
        let m = Self::check_mac(mac)?;
        let verb = if trusted { "trust" } else { "untrust" };
        self.ctl_simple(&[verb], &m, format!("{verb} {m}")).await
    }

    pub async fn remove(&self, mac: &str) -> ApiResult<BtStatus> {
        let m = Self::check_mac(mac)?;
        self.ctl_simple(&["remove"], &m, format!("remove {m}"))
            .await
    }

    /// Reconnects trusted devices at startup (Linux/BlueZ only) and selects
    /// the preferred output if configured (#34).
    pub async fn auto_connect(&self, s: &AppState) -> ApiResult<()> {
        if self.version().await.is_err() {
            return Ok(());
        }
        // first: it waits longer than `show` for a bluetoothd still starting
        let devs = self.run_ctl("devices\n").await?;
        // best effort: a fresh boot leaves the adapter off, trusted devices
        // can only reconnect once it is powered on (#542)
        let _ = self.power_on("auto-connect").await;
        let pref = s.settings.read_or_recover().bluetooth.preferred.clone();
        // all at once: a device out of reach must not hold back the others
        let found = parse_devices(&devs).into_iter();
        join_all(found.map(|(mac, _)| self.reconnect(s, mac, pref.trim()))).await;
        Ok(())
    }

    /// Connects one trusted device, then selects it if it is the preferred one
    /// and it is really connected (#1107).
    async fn reconnect(&self, s: &AppState, mac: String, preferred: &str) {
        let Ok(info) = self.run_ctl(&format!("info {mac}\n")).await else {
            return;
        };
        let mut device = parse_info(&info, &mac);
        if device.trusted && !device.connected {
            match self.act(&["connect"], Some(&mac)).await {
                Ok(Ok(())) => device.connected = true,
                Ok(Err(why)) => tracing::warn!("Bluetooth auto-connect {mac}: {why}"),
                Err(e) => tracing::warn!("Bluetooth auto-connect {mac}: {e}"),
            }
        }
        if device.connected
            && mac.eq_ignore_ascii_case(preferred)
            && let Err(e) = self.set_output(s, &mac).await
        {
            tracing::warn!("Bluetooth output {mac}: {e}");
        }
    }

    /// Selects the audio output corresponding to a Bluetooth MAC (#34):
    /// Linux `bluez_output.<MAC>.a2dp_sink`, Windows WASAPI endpoint matched
    /// by device name. Same persistence as `POST /api/audio/device`.
    pub async fn set_output(&self, s: &AppState, mac: &str) -> ApiResult<PlayerState> {
        let m = Self::check_mac(mac)?;
        // the name only helps to match the output: not worth a long wait
        let info = self.script(&format!("info {m}\n"), SHOW_LIMIT).await;
        let bt_name = info.ok().flatten().map(|o| parse_info(&o, &m).name);
        let devices = s.list_devices();
        let bt_names: Vec<&str> = devices
            .iter()
            .filter(|d| d.is_bluetooth)
            .map(|d| d.name.as_str())
            .collect();
        let name = resolve_output_name(&devices, &m, bt_name.as_deref()).ok_or_else(|| {
            err(format!(
                "no Bluetooth output for {m} (is the device connected?). Bluetooth outputs: {}",
                if bt_names.is_empty() {
                    "none".to_string()
                } else {
                    bt_names.join(", ")
                }
            ))
        })?;
        let resolved =
            auris_player::resolve_device_name(&devices, Some(&name)).map_err(crate::ApiError)?;
        s.engine.select_device(resolved.clone());
        s.persist_player(resolved, OutputMode::Local);
        Ok(s.engine.state())
    }
}
