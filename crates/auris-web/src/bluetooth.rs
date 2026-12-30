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

use axum::{Json, extract::State};
use serde::{Deserialize, Serialize};
use tokio::io::AsyncWriteExt;
use tokio::process::Command;

use auris_core::{AudioDeviceInfo, MutexExt, OutputMode, PlayerState, RwLockExt};

use crate::{ApiResult, AppState};

mod routes;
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

// ---------- pure parsing helpers (unit-tested) ----------

pub(crate) fn is_mac(s: &str) -> bool {
    let t = s.trim();
    t.len() == 17
        && t.split(':')
            .all(|g| g.len() == 2 && g.chars().all(|c| c.is_ascii_hexdigit()))
}

/// `58:4C:9A:01:02:03` -> `bluez_output.58_4C_9A_01_02_03.a2dp_sink`
pub(crate) fn mac_to_alsa(mac: &str) -> String {
    format!("bluez_output.{}.a2dp_sink", mac.trim().replace(':', "_"))
}

/// Inverse of [`mac_to_alsa`]: recovers the MAC from a `bluez_output.*` name.
pub(crate) fn alsa_to_mac(name: &str) -> Option<String> {
    let rest = name.strip_prefix("bluez_output.")?;
    let mac = rest.split('.').next()?;
    if mac.len() != 17 || !mac.contains('_') {
        return None;
    }
    let mac = mac.replace('_', ":");
    is_mac(&mac).then_some(mac)
}

/// Parses `bluetoothctl devices` output: lines `Device <MAC> <name...>`.
pub(crate) fn parse_devices(out: &str) -> Vec<(String, String)> {
    let mut v = Vec::new();
    for line in out.lines() {
        let mut l = line.trim_start();
        if l.starts_with('[') {
            match l.find(']') {
                Some(i) => l = l[i + 1..].trim_start(),
                None => continue,
            }
        }
        if let Some(rest) = l.strip_prefix("Device ") {
            let mut it = rest.splitn(2, ' ');
            if let (Some(mac), Some(name)) = (it.next(), it.next())
                && is_mac(mac)
            {
                v.push((mac.to_string(), name.trim().to_string()));
            }
        }
    }
    v
}

/// Parses `bluetoothctl info <MAC>` output into a [`BtDevice`].
pub(crate) fn parse_info(out: &str, mac: &str) -> BtDevice {
    let mut d = BtDevice {
        mac: mac.to_string(),
        ..Default::default()
    };
    for line in out.lines() {
        let l = line.trim();
        if let Some(v) = l.strip_prefix("Name:") {
            d.name = v.trim().to_string();
        } else if let Some(v) = l.strip_prefix("Paired:") {
            d.paired = v.trim() == "yes";
        } else if let Some(v) = l.strip_prefix("Trusted:") {
            d.trusted = v.trim() == "yes";
        } else if let Some(v) = l.strip_prefix("Connected:") {
            d.connected = v.trim() == "yes";
        } else if l.contains("Audio Sink") || l.contains("0000110b") {
            d.audio = true;
        }
    }
    d
}

/// Parses scan output (`[NEW] Device ...`, `[CHG] Device ... Name: ...`).
pub(crate) fn parse_found(out: &str) -> Vec<(String, String)> {
    let mut order: Vec<String> = Vec::new();
    let mut names: std::collections::HashMap<String, String> = std::collections::HashMap::new();
    let mut gone: std::collections::HashSet<String> = std::collections::HashSet::new();
    for line in out.lines() {
        let l = line.trim();
        if l.starts_with("[DEL]") {
            if let Some(mac) = l.split_whitespace().nth(2)
                && is_mac(mac)
            {
                gone.insert(mac.to_string());
            }
            continue;
        }
        if !(l.starts_with("[NEW]") || l.starts_with("[CHG]")) {
            continue;
        }
        let rest = l
            .strip_prefix("[NEW]")
            .or_else(|| l.strip_prefix("[CHG]"))
            .unwrap_or(l)
            .trim_start();
        if let Some(rest) = rest.strip_prefix("Device ") {
            let mut it = rest.splitn(2, ' ');
            if let (Some(mac), Some(tail)) = (it.next(), it.next()) {
                if !is_mac(mac) {
                    continue;
                }
                if let Some(name) = tail.strip_prefix("Name:") {
                    if !names.contains_key(mac) {
                        order.push(mac.to_string());
                    }
                    names.insert(mac.to_string(), name.trim().to_string());
                } else if !tail.trim().is_empty() && !names.contains_key(mac) {
                    order.push(mac.to_string());
                    names.insert(mac.to_string(), tail.trim().to_string());
                } else if !names.contains_key(mac) {
                    order.push(mac.to_string());
                    names.insert(mac.to_string(), String::new());
                }
            }
        }
    }
    order
        .into_iter()
        .filter(|m| !gone.contains(m))
        .map(|m| (m.clone(), names.get(&m).cloned().unwrap_or_default()))
        .collect()
}

/// Detects a bluetoothctl failure line ("Failed ...", "org.bluez.Error.*").
pub(crate) fn ctl_failed(out: &str) -> Option<String> {
    out.lines()
        .map(str::trim)
        .find(|l| {
            l.contains("Failed")
                || l.contains("org.bluez.Error")
                || l.contains("No such device")
                || l.contains("not available")
        })
        .map(|l| l.to_string())
}

/// Drops agent-registration errors: the agent is only used to confirm pairing,
/// not to discover devices, and bluez answers "Failed to register agent object"
/// when the adapter is off or another client already holds the agent slot.
pub(crate) fn strip_agent_errors(out: &str) -> String {
    out.lines()
        .filter(|l| !l.contains("register agent"))
        .collect::<Vec<_>>()
        .join("\n")
}

/// Maps a Bluetooth MAC (+ optional device name) to a cpal output device.
/// Linux: `bluez_output.<MAC>.a2dp_sink`; Windows: WASAPI endpoint whose
/// name contains the Bluetooth device name.
pub(crate) fn resolve_output_name(
    devices: &[AudioDeviceInfo],
    mac: &str,
    bt_name: Option<&str>,
) -> Option<String> {
    let want = mac_to_alsa(mac);
    if let Some(d) = devices.iter().find(|d| d.name == want) {
        return Some(d.name.clone());
    }
    if let Some(d) = devices
        .iter()
        .find(|d| d.is_bluetooth && d.name.starts_with(&want))
    {
        return Some(d.name.clone());
    }
    let mac_u = mac.trim().replace(':', "_");
    if let Some(d) = devices
        .iter()
        .find(|d| d.is_bluetooth && d.name.contains(&mac_u))
    {
        return Some(d.name.clone());
    }
    if let Some(n) = bt_name {
        let nl = n.to_ascii_lowercase();
        if !nl.is_empty()
            && let Some(d) = devices
                .iter()
                .find(|d| d.is_bluetooth && d.name.to_ascii_lowercase().contains(&nl))
        {
            return Some(d.name.clone());
        }
    }
    None
}

fn push_log(log: &mut Vec<String>, line: String) {
    log.push(line);
    let len = log.len();
    if len > LOG_TAIL {
        log.drain(..len - LOG_TAIL);
    }
}

// ---------- hub ----------

fn parse_version_line(out: &str) -> String {
    out.lines()
        .find_map(|l| {
            l.split_whitespace()
                .find(|w| w.chars().any(|c| c.is_ascii_digit()))
        })
        .unwrap_or("")
        .to_string()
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
        {
            self.inner.lock_or_recover().scanning = true;
        }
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
            self.inner.lock_or_recover().scanning = false;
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
        {
            let mut inner = self.inner.lock_or_recover();
            inner.scanning = false;
            inner.found = found;
        }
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

// ---------- HTTP handlers ----------

fn with_outputs(s: &AppState, mut st: BtStatus) -> BtStatus {
    st.bt_outputs = s
        .list_devices()
        .into_iter()
        .filter(|d| d.is_bluetooth)
        .map(|d| BtOutput {
            mac: alsa_to_mac(&d.name),
            name: d.name,
            is_default: d.is_default,
        })
        .collect();
    st
}

#[derive(Deserialize)]
pub struct ScanBody {
    #[serde(default)]
    pub on: bool,
}

#[derive(Deserialize)]
pub struct MacBody {
    pub mac: String,
    #[serde(default)]
    pub trusted: bool,
}

pub async fn get_status(State(s): State<AppState>) -> Json<BtStatus> {
    Json(with_outputs(&s, s.bt.refresh().await))
}

pub async fn post_scan(
    State(s): State<AppState>,
    Json(b): Json<ScanBody>,
) -> ApiResult<Json<BtStatus>> {
    Ok(Json(with_outputs(&s, s.bt.scan(b.on).await?)))
}

pub async fn post_pair(
    State(s): State<AppState>,
    Json(b): Json<MacBody>,
) -> ApiResult<Json<BtStatus>> {
    Ok(Json(with_outputs(&s, s.bt.pair(&b.mac).await?)))
}

pub async fn post_connect(
    State(s): State<AppState>,
    Json(b): Json<MacBody>,
) -> ApiResult<Json<BtStatus>> {
    Ok(Json(with_outputs(&s, s.bt.connect(&b.mac).await?)))
}

pub async fn post_disconnect(
    State(s): State<AppState>,
    Json(b): Json<MacBody>,
) -> ApiResult<Json<BtStatus>> {
    Ok(Json(with_outputs(&s, s.bt.disconnect(&b.mac).await?)))
}

pub async fn post_trust(
    State(s): State<AppState>,
    Json(b): Json<MacBody>,
) -> ApiResult<Json<BtStatus>> {
    Ok(Json(with_outputs(&s, s.bt.trust(&b.mac, b.trusted).await?)))
}

pub async fn post_remove(
    State(s): State<AppState>,
    Json(b): Json<MacBody>,
) -> ApiResult<Json<BtStatus>> {
    Ok(Json(with_outputs(&s, s.bt.remove(&b.mac).await?)))
}

pub async fn post_output(
    State(s): State<AppState>,
    Json(b): Json<MacBody>,
) -> ApiResult<Json<PlayerState>> {
    Ok(Json(s.bt.set_output(&s, &b.mac).await?))
}

// ---------- tests (TDD) ----------

#[cfg(test)]
mod tests {
    use super::*;

    fn dev(name: &str, is_default: bool, bt: bool) -> AudioDeviceInfo {
        AudioDeviceInfo {
            name: name.to_string(),
            is_default,
            sample_rates: vec![44100],
            supports_i24: false,
            supports_f32: true,
            max_channels: 2,
            is_bluetooth: bt,
        }
    }

    #[test]
    fn mac_valide_34() {
        assert!(is_mac("58:4C:9A:01:02:03"));
        assert!(is_mac("aa:bb:cc:dd:ee:ff"));
        assert!(!is_mac("58:4C:9A:01:02"));
        assert!(!is_mac("ZZ:4C:9A:01:02:03"));
        assert!(!is_mac("not a mac"));
        assert!(!is_mac(""));
    }

    #[test]
    fn mac_alsa_roundtrip_34() {
        let a = mac_to_alsa("58:4C:9A:01:02:03");
        assert_eq!(a, "bluez_output.58_4C_9A_01_02_03.a2dp_sink");
        assert_eq!(alsa_to_mac(&a), Some("58:4C:9A:01:02:03".to_string()));
        assert_eq!(alsa_to_mac("Haut-parleurs (Realtek)"), None);
        assert_eq!(alsa_to_mac("bluez_output.pas-une-mac.a2dp_sink"), None);
    }

    #[test]
    fn parse_devices_34() {
        let out = "Controller 00:11:22:33:44:55 (public)\n\tName: auris-pc\nDevice 58:4C:9A:01:02:03 Eris Sub 8BT\nDevice AA:BB:CC:DD:EE:FF WH-1000XM4\n";
        let v = parse_devices(out);
        assert_eq!(
            v,
            vec![
                ("58:4C:9A:01:02:03".to_string(), "Eris Sub 8BT".to_string()),
                ("AA:BB:CC:DD:EE:FF".to_string(), "WH-1000XM4".to_string()),
            ]
        );
        assert!(parse_devices("").is_empty());
        assert!(parse_devices("Device XX:bad line").is_empty());
    }

    #[test]
    fn parse_info_34() {
        let out = "Device 58:4C:9A:01:02:03 (public)\n\tName: Eris Sub 8BT\n\tAlias: Eris Sub 8BT\n\tPaired: yes\n\tTrusted: yes\n\tConnected: yes\n\tUUID: Audio Sink        (0000110b-0000-1000-8000-00805f9b34fb)\n\tUUID: A/V Remote Control Target (0000110c-0000-1000-8000-00805f9b34fb)\n";
        let d = parse_info(out, "58:4C:9A:01:02:03");
        assert_eq!(d.name, "Eris Sub 8BT");
        assert!(d.paired && d.trusted && d.connected && d.audio);
        // device sans profil audio (ex. clavier)
        let out2 = "Device 11:22:33:44:55:66 (public)\n\tName: Clavier\n\tPaired: yes\n\tConnected: no\n\tUUID: Human Interface Device (00001124-...)\n";
        let d2 = parse_info(out2, "11:22:33:44:55:66");
        assert!(d2.paired && !d2.connected && !d2.audio);
    }

    #[test]
    fn parse_found_34() {
        let out = "[NEW] Device 58:4C:9A:01:02:03 Eris Sub 8BT\n[CHG] Device 58:4C:9A:01:02:03 RSSI: -60\n[NEW] Device AA:BB:CC:DD:EE:FF\n[CHG] Device AA:BB:CC:DD:EE:FF Name: WH-1000XM4\n[DEL] Device AA:BB:CC:DD:EE:FF\n";
        let v = parse_found(out);
        assert_eq!(
            v,
            vec![("58:4C:9A:01:02:03".to_string(), "Eris Sub 8BT".to_string())]
        );
    }

    #[test]
    fn ctl_failed_34() {
        assert!(ctl_failed("Pairing successful").is_none());
        assert!(ctl_failed("Connection: Successful").is_none());
        let e = ctl_failed("Failed to connect: org.bluez.Error.Failed").unwrap();
        assert!(e.contains("Failed"), "{e}");
        assert!(ctl_failed("Device 58:.. not available").is_some());
    }

    #[test]
    fn resolve_output_name_34() {
        let devs = vec![
            dev("bluez_output.58_4C_9A_01_02_03.a2dp_sink", false, true),
            dev("Eris Sub 8BT Stereo", false, true),
            dev("Haut-parleurs (Realtek)", true, false),
        ];
        // Linux: mapping MAC -> bluez_output exact
        assert_eq!(
            resolve_output_name(&devs, "58:4C:9A:01:02:03", Some("Eris Sub 8BT")),
            Some("bluez_output.58_4C_9A_01_02_03.a2dp_sink".into())
        );
        // Windows: appairage par nom du device BT sur une sortie is_bluetooth
        let devs_win = &devs[1..];
        assert_eq!(
            resolve_output_name(devs_win, "58:4C:9A:01:02:03", Some("Eris Sub 8BT")),
            Some("Eris Sub 8BT Stereo".into())
        );
        // MAC inconnue, pas de sortie BT -> None
        assert_eq!(
            resolve_output_name(&devs, "11:22:33:44:55:66", Some("Inconnu")),
            None
        );
        // une sortie non-BT n'est jamais choisie via un nom BT
        assert_eq!(
            resolve_output_name(&[devs[2].clone()], "58:4C:9A:01:02:03", Some("Realtek")),
            None
        );
    }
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

    #[test]
    fn strip_agent_errors_542() {
        // agent registration is only needed for pairing: a scan must not fail
        // on "Failed to register agent object" (adapter off, or another client
        // holding the agent slot)
        let out = "Failed to register agent object\n[NEW] Device 58:4C:9A:01:02:03 Eris Sub 8BT\n";
        let clean = strip_agent_errors(out);
        assert!(!clean.contains("register agent"), "{clean}");
        assert!(ctl_failed(&clean).is_none());
        // raw output still fails (pair path stays strict)
        assert!(ctl_failed(out).is_some());
        // a real discovery failure is not masked
        let out2 = "Failed to start discovery: org.bluez.Error.Failed\n";
        assert!(ctl_failed(&strip_agent_errors(out2)).is_some());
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
}
