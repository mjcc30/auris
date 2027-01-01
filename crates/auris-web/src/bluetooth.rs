//! Bluetooth audio output ("Wireless Output Manager" equivalent) — #34.
//!
//! Management (scan / pair / trust / connect / disconnect / remove) is delegated
//! to the BlueZ `bluetoothctl` CLI, driven as a child process with a scripted
//! stdin — same pattern as librespot (#24). The binary is overridable via
//! `AURIS_BLUETOOTHCTL_BIN` (mock in tests). When it is absent (e.g. Windows),
//! the API still answers with `available: false`: pairing is then done in the
//! OS settings and connected Bluetooth devices appear as regular audio
//! outputs (`is_bluetooth` in `GET /api/audio/devices`).
//!
//! The audio itself flows through the system sound server: a connected A2DP
//! device shows up as a cpal device named `bluez_output.<MAC>.a2dp_sink`
//! (Linux) or as a WASAPI endpoint (Windows). `POST /api/bluetooth/output`
//! maps the chosen MAC to that output and selects it on the engine.

use std::sync::{Arc, Mutex};
use std::time::Duration;

use serde::{Deserialize, Serialize};
use tokio::io::AsyncWriteExt;
use tokio::process::Command;

use auris_core::{MutexExt, OutputMode, PlayerState, RwLockExt};

use crate::{ApiResult, AppState, contain::OnDrop};

mod parse;
mod routes;
#[cfg(all(test, not(windows)))]
mod tests;

use parse::{
    ctl_failed, is_mac, parse_devices, parse_found, parse_info, parse_version_line,
    resolve_output_name, strip_agent_errors,
};
pub(crate) use routes::router;

fn err(msg: impl Into<String>) -> crate::ApiError {
    crate::ApiError(auris_core::AurisError::other(msg.into()))
}

const LOG_TAIL: usize = 200;
const CTL_TIMEOUT_SECS: u64 = 20;
/// Default scan window when `POST /api/bluetooth/scan {"on": true}`.
const SCAN_WINDOW_SECS: u64 = 8;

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
    pub scanning: bool,
    /// Known (paired) devices.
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

    /// Runs `bluetoothctl` with a scripted stdin, returns combined output.
    async fn run_ctl(&self, script: &str) -> ApiResult<String> {
        let mut cmd = Command::new(&self.bin);
        cmd.stdin(std::process::Stdio::piped())
            .stdout(std::process::Stdio::piped())
            .stderr(std::process::Stdio::piped())
            .kill_on_drop(true);
        let mut child = cmd.spawn().map_err(|e| {
            err(format!(
                "bluetoothctl `{}` non exécutable: {e} (installez bluez ou définissez AURIS_BLUETOOTHCTL_BIN)",
                self.bin
            ))
        })?;
        {
            let mut stdin = child.stdin.take().unwrap();
            stdin
                .write_all(script.as_bytes())
                .await
                .map_err(|e| err(format!("bluetoothctl stdin: {e}")))?;
            let _ = stdin.shutdown().await;
        }
        let waited = tokio::time::timeout(
            Duration::from_secs(CTL_TIMEOUT_SECS),
            child.wait_with_output(),
        )
        .await
        .map_err(|_| err("bluetoothctl: timeout"))?
        .map_err(|e| err(format!("bluetoothctl: {e}")))?;
        Ok(format!(
            "{}{}",
            String::from_utf8_lossy(&waited.stdout),
            String::from_utf8_lossy(&waited.stderr)
        ))
    }

    async fn available(&self) -> bool {
        self.run_ctl("version\nquit\n").await.is_ok()
    }

    /// Powers the adapter on (`power on`) and waits for `Powered: yes` — bluez
    /// applies the property asynchronously, so poll `power show`. No-op when
    /// bluetoothctl is absent (the caller's spawn error is the meaningful one).
    async fn power_on(&self, what: &str) -> ApiResult<()> {
        if !self.available().await {
            return Ok(());
        }
        let _ = self.run_ctl("power on\n").await;
        for _ in 0..8 {
            match self.run_ctl("power show\n").await {
                Ok(p) if p.lines().any(|l| l.contains("Powered: yes")) => return Ok(()),
                Ok(_) => {}
                Err(_) => return Ok(()), // transient: let the real command report it
            }
            tokio::time::sleep(Duration::from_millis(250)).await;
        }
        Err(err(format!(
            "{what}: adaptateur Bluetooth éteint (`power on` sans effet) — vérifiez rfkill / hci0"
        )))
    }

    /// Fresh status: probe + adapter power + known devices (BlueZ side).
    /// `bt_outputs` is filled by the handler from the injectable device lister.
    pub async fn refresh(&self) -> BtStatus {
        let os = Self::os_name().to_string();
        let version_out = self.run_ctl("version\nquit\n").await;
        let (available, version) = match &version_out {
            Ok(o) => (true, parse_version_line(o)),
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
            scanning,
            devices: Vec::new(),
            found,
            bt_outputs: Vec::new(),
            log: Vec::new(),
            error: None,
        };
        if let Err(e) = &version_out {
            st.error = Some(format!("bluetoothctl indisponible: {e}"));
            push_log(&mut st.log, st.error.clone().unwrap());
        }
        if available {
            if let Ok(p) = self.run_ctl("power show\n").await {
                st.adapter_on = p.lines().any(|l| l.contains("Powered: yes"));
            }
            if let Ok(d) = self.run_ctl("devices\n").await {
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
            let _ = self.run_ctl("scan off\n").await;
            self.inner.lock_or_recover().scanning = false;
            return Ok(self.refresh().await);
        }
        // the adapter may be off (fresh boot): power it on before scanning,
        // otherwise bluez fails agent registration / discovery (#542)
        self.power_on("scan").await?;
        self.inner.lock_or_recover().scanning = true;
        let scanning = OnDrop(|| self.inner.lock_or_recover().scanning = false);
        let mut cmd = Command::new(&self.bin);
        cmd.stdin(std::process::Stdio::piped())
            .stdout(std::process::Stdio::piped())
            .stderr(std::process::Stdio::piped())
            .kill_on_drop(true);
        let mut child = cmd.spawn().map_err(|e| {
            err(format!(
                "bluetoothctl `{}` non exécutable: {e} (installez bluez ou définissez AURIS_BLUETOOTHCTL_BIN)",
                self.bin
            ))
        })?;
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
        let text = format!(
            "{}{}",
            String::from_utf8_lossy(&waited.stdout),
            String::from_utf8_lossy(&waited.stderr)
        );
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

    fn check_mac(mac: &str) -> ApiResult<String> {
        let m = mac.trim().to_string();
        if !is_mac(&m) {
            return Err(err(format!(
                "MAC invalide: `{mac}` (attendu AA:BB:CC:DD:EE:FF)"
            )));
        }
        Ok(m)
    }

    async fn ctl_simple(&self, script: &str, what: String) -> ApiResult<BtStatus> {
        let out = self.run_ctl(script).await?;
        if let Some(f) = ctl_failed(&out) {
            return Err(err(format!("{what}: {f}")));
        }
        Ok(self.refresh().await)
    }

    pub async fn pair(&self, mac: &str) -> ApiResult<BtStatus> {
        let m = Self::check_mac(mac)?;
        self.power_on(&format!("appariement {m}")).await?;
        self.ctl_simple(
            &format!("agent on\ndefault-agent\npair {m}\n"),
            format!("appariement {m}"),
        )
        .await
    }

    pub async fn connect(&self, mac: &str) -> ApiResult<BtStatus> {
        let m = Self::check_mac(mac)?;
        self.power_on(&format!("connexion {m}")).await?;
        self.ctl_simple(&format!("connect {m}\n"), format!("connexion {m}"))
            .await
    }

    pub async fn disconnect(&self, mac: &str) -> ApiResult<BtStatus> {
        let m = Self::check_mac(mac)?;
        self.ctl_simple(&format!("disconnect {m}\n"), format!("déconnexion {m}"))
            .await
    }

    pub async fn trust(&self, mac: &str, trusted: bool) -> ApiResult<BtStatus> {
        let m = Self::check_mac(mac)?;
        let verb = if trusted { "trust" } else { "untrust" };
        self.ctl_simple(&format!("{verb} {m}\n"), format!("{verb} {m}"))
            .await
    }

    pub async fn remove(&self, mac: &str) -> ApiResult<BtStatus> {
        let m = Self::check_mac(mac)?;
        self.ctl_simple(&format!("remove {m}\n"), format!("suppression {m}"))
            .await
    }

    /// Reconnects trusted devices at startup (Linux/BlueZ only) and selects
    /// the preferred output if configured (#34).
    pub async fn auto_connect(&self, s: &AppState) -> ApiResult<()> {
        if !self.available().await {
            return Ok(());
        }
        // best effort: a fresh boot leaves the adapter off, trusted devices
        // can only reconnect once it is powered on (#542)
        let _ = self.power_on("auto-connexion").await;
        let devs = self.run_ctl("devices\n").await?;
        let mut preferred_connected = false;
        let pref = s.settings.read_or_recover().bluetooth.preferred.clone();
        for (mac, _n) in parse_devices(&devs) {
            if let Ok(info) = self.run_ctl(&format!("info {mac}\n")).await {
                let d = parse_info(&info, &mac);
                if d.trusted && !d.connected {
                    let _ = self.run_ctl(&format!("connect {mac}\n")).await;
                }
                if !pref.is_empty() && mac.eq_ignore_ascii_case(pref.trim()) {
                    preferred_connected = true;
                }
            }
        }
        if preferred_connected && !pref.trim().is_empty() {
            let _ = self.set_output(s, &pref).await;
        }
        Ok(())
    }

    /// Selects the audio output corresponding to a Bluetooth MAC (#34):
    /// Linux `bluez_output.<MAC>.a2dp_sink`, Windows WASAPI endpoint matched
    /// by device name. Same persistence as `POST /api/audio/device`.
    pub async fn set_output(&self, s: &AppState, mac: &str) -> ApiResult<PlayerState> {
        let m = Self::check_mac(mac)?;
        let bt_name = if self.available().await {
            self.run_ctl(&format!("info {m}\n"))
                .await
                .ok()
                .map(|o| parse_info(&o, &m).name)
        } else {
            None
        };
        let devices = s.list_devices();
        let bt_names: Vec<&str> = devices
            .iter()
            .filter(|d| d.is_bluetooth)
            .map(|d| d.name.as_str())
            .collect();
        let name = resolve_output_name(&devices, &m, bt_name.as_deref()).ok_or_else(|| {
            err(format!(
                "sortie Bluetooth introuvable pour {m} (appareil connecté ?) — sorties BT: {}",
                if bt_names.is_empty() {
                    "aucune".to_string()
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
