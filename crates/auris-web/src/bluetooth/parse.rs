//! Pure parsing of `bluetoothctl` output and MAC/output-name mapping.

use auris_core::AudioDeviceInfo;

/// Removes what `bluetoothctl` writes for a terminal even into a pipe: colour
/// and erase sequences, and `\r`, which starts a new line over the prompt.
pub(crate) fn clean(out: &str) -> String {
    let mut text = String::with_capacity(out.len());
    let mut chars = out.chars();
    while let Some(c) = chars.next() {
        match c {
            // `ESC [ parameters letter`
            '\x1b' if chars.next() == Some('[') => {
                chars.find(|c| ('@'..='~').contains(c));
            }
            '\r' => text.push('\n'),
            '\n' | '\t' => text.push(c),
            c if c.is_control() => {}
            c => text.push(c),
        }
    }
    text
}

/// The six numbers of `AA:BB:CC:DD:EE:FF`, in either case, spaces around allowed.
pub(crate) fn parse_mac(s: &str) -> Option<[u8; 6]> {
    let mut mac = [0; 6];
    let mut groups = s.trim().split(':');
    for byte in &mut mac {
        // `from_str_radix` alone would also take a sign (`+A`)
        let g = groups
            .next()
            .filter(|g| g.len() == 2 && g.bytes().all(|b| b.is_ascii_hexdigit()))?;
        *byte = u8::from_str_radix(g, 16).ok()?;
    }
    groups.next().is_none().then_some(mac)
}

pub(crate) fn is_mac(s: &str) -> bool {
    parse_mac(s).is_some()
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
        // `[NEW]` ends with the name, `[CHG]` with a property and its value
        let (new, rest) = match (l.strip_prefix("[NEW]"), l.strip_prefix("[CHG]")) {
            (Some(rest), _) => (true, rest),
            (_, Some(rest)) => (false, rest),
            _ => continue,
        };
        if let Some(rest) = rest.trim_start().strip_prefix("Device ") {
            let mut it = rest.splitn(2, ' ');
            if let (Some(mac), Some(tail)) = (it.next(), it.next()) {
                if !is_mac(mac) {
                    continue;
                }
                if !names.contains_key(mac) {
                    order.push(mac.to_string());
                    names.insert(mac.to_string(), String::new());
                }
                let name = tail.strip_prefix("Name:").or_else(|| new.then_some(tail));
                if let Some(name) = name {
                    names.insert(mac.to_string(), name.trim().to_string());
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

/// The number of `bluetoothctl --version` (`bluetoothctl: 5.82`), empty when
/// the line is not there.
pub(crate) fn parse_version_line(out: &str) -> String {
    out.lines()
        .find_map(|l| l.trim().strip_prefix("bluetoothctl:"))
        .map_or_else(String::new, |v| v.trim().to_string())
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

    /// Captured from bluez 5.82 driven through a pipe.
    #[test]
    fn clean_real_bluez_output_1107() {
        let raw = "Waiting to connect to bluetoothd...\r\x1b[19P\x1b[0;94m[bluetoothctl]> \x1b[0mversion\nVersion 5.82\n\x1b[0;94m[bluetoothctl]> \x1b[0m\r\x1b[K";
        let text = clean(raw);
        assert!(!text.contains(['\x1b', '\r']), "{text:?}");
        assert!(text.contains("\nVersion 5.82\n"), "{text:?}");
        assert_eq!(parse_version_line("bluetoothctl: 5.82\n"), "5.82");
        // neither the script's `version` nor the controller's `Version:` line
        assert_eq!(parse_version_line(&text), "");
        assert_eq!(parse_version_line("\tVersion: 0x09 (9)\n"), "");
        let event = clean("\r\x1b[K[\x1b[0;92mNEW\x1b[0m] Device 58:4C:9A:01:02:03 Eris\n");
        assert_eq!(parse_found(&event)[0].1, "Eris");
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
    fn a_mac_is_rebuilt_from_its_six_numbers_1107() {
        let checked = |s| crate::bluetooth::BluetoothHub::check_mac(s).ok();
        assert_eq!(
            checked(" aa:bb:0c:dd:ee:0f ").as_deref(),
            Some("AA:BB:0C:DD:EE:0F")
        );
        for wrong in [
            "+A:BB:CC:DD:EE:FF",
            "-A:BB:CC:DD:EE:FF",
            "AA:BB:CC:DD:EE",
            "AA:BB:CC:DD:EE:FF:00",
            "AA:BB:CC:DD:EE:F",
            "AAA:B:CC:DD:EE:FF",
            "GG:BB:CC:DD:EE:FF",
            "AA-BB-CC-DD-EE-FF",
            "AA:BB:CC:DD:EE:é",
            "AA:BB:CC:DD:EE:FF;id",
        ] {
            assert!(!is_mac(wrong), "{wrong}");
            assert_eq!(checked(wrong), None, "{wrong}");
        }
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
