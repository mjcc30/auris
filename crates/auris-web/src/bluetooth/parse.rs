//! Pure parsing of `bluetoothctl` output and MAC/output-name mapping.

use auris_core::AudioDeviceInfo;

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

/// Parses `bluetoothctl info <MAC>` output into a [`BtDevice`](super::BtDevice).
pub(crate) fn parse_info(out: &str, mac: &str) -> super::BtDevice {
    let mut d = super::BtDevice {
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

pub(crate) fn parse_version_line(out: &str) -> String {
    out.lines()
        .find_map(|l| {
            l.split_whitespace()
                .find(|w| w.chars().any(|c| c.is_ascii_digit()))
        })
        .unwrap_or("")
        .to_string()
}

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
}
