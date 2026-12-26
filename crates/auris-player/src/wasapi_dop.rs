//! DoP on Windows (WASAPI).
//!
//! cpal always opens its streams in shared mode (`AUDCLNT_SHAREMODE_SHARED`
//! with `AUTOCONVERTPCM`) — the Windows audio engine only delivers to the DAC the
//! device's "mix format" and resamples everything else. A
//! DoP stream at 176.4 kHz (DSD64) therefore goes out as 48 kHz float32 on the iBasso and the
//! DoP markers are destroyed before the DAC. WASAPI passes the stream
//! through as-is when it is at the mix format: `ensure_dop_carrier` therefore writes the
//! device's "Default Format" as 24-bit PCM at the DoP carrier.
//! The change is persistent (MMDevices registry) but the audio engine
//! only adopts it at its next start (Audio service / reboot).

use std::fmt;

use serde::{Deserialize, Serialize};

/// Current mix format of a WASAPI render endpoint.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct MixFormat {
    pub rate: u32,
    pub channels: u16,
    pub bits_per_sample: u16,
    /// true if floating point (IEEE_FLOAT tag or extensible float).
    pub is_float: bool,
}

impl fmt::Display for MixFormat {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(
            f,
            "{} Hz, {} bits {}, {} ch",
            self.rate,
            self.bits_per_sample,
            if self.is_float { "float" } else { "PCM" },
            self.channels
        )
    }
}

/// Builds the WAVEFORMATEX (18 bytes, PCM tag) of the WASAPI "Default Format":
/// 24-bit PCM at the DoP carrier, `channels` channels.
pub fn dop_default_format_bytes(rate: u32, channels: u16) -> Vec<u8> {
    let block_align = channels.saturating_mul(3);
    let byte_rate = rate.saturating_mul(block_align as u32);
    let mut b = Vec::with_capacity(18);
    b.extend_from_slice(&1u16.to_le_bytes()); // wFormatTag = WAVE_FORMAT_PCM
    b.extend_from_slice(&channels.to_le_bytes()); // nChannels
    b.extend_from_slice(&rate.to_le_bytes()); // nSamplesPerSec
    b.extend_from_slice(&byte_rate.to_le_bytes()); // nAvgBytesPerSec
    b.extend_from_slice(&block_align.to_le_bytes()); // nBlockAlign
    b.extend_from_slice(&24u16.to_le_bytes()); // wBitsPerSample
    b.extend_from_slice(&0u16.to_le_bytes()); // cbSize
    b
}

/// Comparison insensitive to case and punctuation.
#[cfg_attr(not(target_os = "windows"), allow(dead_code))]
pub(crate) fn normalize(s: &str) -> String {
    s.chars()
        .filter(|c| c.is_alphanumeric())
        .flat_map(|c| c.to_lowercase())
        .collect()
}

/// cpal sometimes prefixes the WASAPI name with the card index:
/// "Headphones (2- iBasso-DC03-Pro)" on the cpal side vs "Headphones (iBasso-DC03-Pro)"
/// On the WASAPI side the "(NNN- " numeric prefix is stripped before comparing.
#[cfg_attr(not(target_os = "windows"), allow(dead_code))]
pub(crate) fn strip_card_prefix(s: &str) -> String {
    let b = s.as_bytes();
    let mut i = 0;
    while i + 3 < b.len() {
        if b[i] == b'(' && b[i + 1].is_ascii_digit() {
            let mut j = i + 1;
            while j < b.len() && b[j].is_ascii_digit() {
                j += 1;
            }
            if j + 1 < b.len() && b[j] == b'-' && b[j + 1] == b' ' {
                return format!("{}({}", &s[..i + 1], &s[j + 2..]);
            }
        }
        i += 1;
    }
    s.to_string()
}

/// Mix format of the chosen render device (default endpoint if
/// `None`). `None` off Windows or if the device is not found.
pub fn device_mix_format(device_name: Option<&str>) -> Option<MixFormat> {
    imp::device_mix_format(device_name)
}

/// Mix format of each active render endpoint: `(friendly name, mix)`.
/// Empty off Windows.
pub fn all_mix_formats() -> Vec<(String, MixFormat)> {
    imp::all_mix_formats()
}

/// Makes sure the device's WASAPI "Default Format" is 24-bit PCM at
/// `dop_rate` (DoP carrier: 176 400 Hz for DSD64, 352 800 for DSD128…).
///
/// Returns `Ok(true)` if the format was written (a restart of the
/// Windows audio service may be needed for the engine to adopt it),
/// `Ok(false)` if the mix format was already correct or off Windows.
pub fn ensure_dop_carrier(device_name: Option<&str>, dop_rate: u32) -> Result<bool, String> {
    imp::ensure_dop_carrier(device_name, dop_rate)
}

/// Persisted "Default Format" of the device (MMDevices registry — readable without
/// admin). This is the format the engine will adopt at the next DAC replug /
/// audio service restart. `None` off Windows or if unreadable.
pub fn device_default_format(device_name: Option<&str>) -> Option<MixFormat> {
    imp::device_default_format(device_name)
}

/// Restarts the Windows Audio service elevated (UAC prompt): this is what
/// forces the engine to re-adopt the Default Format written while at rest, without
/// having to replug the DAC.
pub fn restart_audio_service() -> std::result::Result<String, String> {
    imp::restart_audio_service()
}

/// IEEE float SubFormat GUID in little-endian (KSDATAFORMAT_SUBTYPE_IEEE_FLOAT).
const SUBFORMAT_IEEE_FLOAT_LE: [u8; 16] = [
    0x03, 0x00, 0x00, 0x00, 0x00, 0x00, 0x10, 0x00, 0x80, 0x00, 0x00, 0xaa, 0x00, 0x38, 0x9b, 0x71,
];

/// Parses a blob containing a WAVEFORMATEX (possibly preceded by the
/// 8-byte PROPVARIANT header) into `MixFormat`.
pub fn parse_waveformatex(b: &[u8]) -> Option<MixFormat> {
    for off in [0usize, 8] {
        let w = b.get(off..off + 18)?;
        let tag = u16::from_le_bytes([w[0], w[1]]);
        if tag != 1 && tag != 3 && tag != 0xFFFE {
            continue;
        }
        let channels = u16::from_le_bytes([w[2], w[3]]);
        let rate = u32::from_le_bytes([w[4], w[5], w[6], w[7]]);
        let bits = u16::from_le_bytes([w[14], w[15]]);
        if !(1..=8).contains(&channels) || !(8_000..=1_536_000).contains(&rate) {
            continue;
        }
        let is_float = tag == 3
            || (tag == 0xFFFE
                && b.len() >= off + 40
                && b[off + 24..off + 40] == SUBFORMAT_IEEE_FLOAT_LE);
        return Some(MixFormat {
            rate,
            channels,
            bits_per_sample: bits,
            is_float,
        });
    }
    None
}

/// Tells whether the current WASAPI mix format is compatible with a DoP stream at
/// `carrier` Hz: it must be integer PCM (not float) at exactly the carrier,
/// otherwise the engine resamples and destroys the DoP markers (or the driver
/// flat-out refuses the stream in shared mode, e.g. Default Format 32-bit/384 kHz
/// on some USB DACs).
///
/// Returns an actionable help message if incompatible, `None` otherwise.
pub fn dop_mismatch_hint(mix: Option<MixFormat>, carrier: u32) -> Option<String> {
    let m = mix?;
    if m.is_float || m.rate != carrier {
        Some(format!(
            "DoP: mix format WASAPI actuel {m} incompatible avec la porteuse {carrier} Hz — \
             lancez `auris audio-dop-setup --rate {carrier}` au repos (aucune lecture en cours), \
             puis rebranchez le DAC USB ou redemarrez le service Audio Windows pour que le moteur adopte le PCM 24 bits / {carrier} Hz"
        ))
    } else {
        None
    }
}

#[cfg(not(target_os = "windows"))]
mod imp {
    use super::MixFormat;

    pub fn device_mix_format(_device_name: Option<&str>) -> Option<MixFormat> {
        None
    }

    pub fn all_mix_formats() -> Vec<(String, MixFormat)> {
        Vec::new()
    }

    pub fn ensure_dop_carrier(_device_name: Option<&str>, _dop_rate: u32) -> Result<bool, String> {
        Ok(false)
    }

    pub fn device_default_format(_device_name: Option<&str>) -> Option<MixFormat> {
        None
    }

    pub fn restart_audio_service() -> std::result::Result<String, String> {
        Err("Redémarrage du service audio : disponible sous Windows uniquement (sinon rebranchez le DAC USB).".into())
    }
}

#[cfg(target_os = "windows")]
pub(crate) use imp::{ComGuard, find_device_by_name};

#[cfg(target_os = "windows")]
mod imp {
    use super::{MixFormat, dop_default_format_bytes, normalize, strip_card_prefix};
    use windows::Win32::Devices::FunctionDiscovery::PKEY_Device_FriendlyName;
    use windows::Win32::Foundation::RPC_E_CHANGED_MODE;
    use windows::Win32::Media::Audio::{
        DEVICE_STATE_ACTIVE, IAudioClient, IMMDevice, IMMDeviceCollection, IMMDeviceEnumerator,
        MMDeviceEnumerator, PKEY_AudioEngine_DeviceFormat, WAVEFORMATEX, WAVEFORMATEXTENSIBLE,
        eMultimedia, eRender,
    };
    use windows::Win32::System::Com::StructuredStorage::{InitPropVariantFromBuffer, PROPVARIANT};
    use windows::Win32::System::Com::{
        CLSCTX_ALL, COINIT_MULTITHREADED, CoCreateInstance, CoInitializeEx, CoTaskMemFree,
        CoUninitialize, STGM_READ, STGM_READWRITE,
    };
    use windows::Win32::System::Variant::VT_LPWSTR;
    use windows::Win32::UI::Shell::PropertiesSystem::IPropertyStore;
    use windows::core::{GUID, Result};

    const SUBTYPE_IEEE_FLOAT: GUID = GUID::from_u128(0x0000_0003_0000_0010_8000_00aa_0038_9b71);

    /// Initializes COM for the current thread (no-op if already initialized).
    pub(crate) struct ComGuard(bool);

    impl ComGuard {
        pub(crate) fn new() -> Result<ComGuard> {
            let hr = unsafe { CoInitializeEx(None, COINIT_MULTITHREADED) };
            if hr.is_ok() {
                Ok(ComGuard(true))
            } else if hr == RPC_E_CHANGED_MODE {
                Ok(ComGuard(false))
            } else {
                Err(windows::core::Error::from(hr))
            }
        }
    }

    impl Drop for ComGuard {
        fn drop(&mut self) {
            if self.0 {
                unsafe { CoUninitialize() }
            }
        }
    }

    unsafe fn enumerator() -> Result<IMMDeviceEnumerator> {
        unsafe { CoCreateInstance(&MMDeviceEnumerator, None, CLSCTX_ALL) }
    }

    unsafe fn endpoints() -> Result<Vec<IMMDevice>> {
        let en = unsafe { enumerator()? };
        let coll: IMMDeviceCollection =
            unsafe { en.EnumAudioEndpoints(eRender, DEVICE_STATE_ACTIVE)? };
        let n = unsafe { coll.GetCount()? };
        let mut v = Vec::with_capacity(n as usize);
        for i in 0..n {
            v.push(unsafe { coll.Item(i)? });
        }
        Ok(v)
    }

    unsafe fn friendly_name(dev: &IMMDevice) -> String {
        let Ok(store) = (unsafe { dev.OpenPropertyStore(STGM_READ) }) else {
            return String::new();
        };
        let Ok(pv) = (unsafe { store.GetValue(&PKEY_Device_FriendlyName) }) else {
            return String::new();
        };
        if pv.vt() != VT_LPWSTR {
            return String::new();
        }
        let p = unsafe { pv.Anonymous.Anonymous.Anonymous.pwszVal };
        if p.is_null() {
            String::new()
        } else {
            unsafe { p.to_string() }.unwrap_or_default()
        }
    }

    /// Device corresponding to the cpal name, otherwise the default render endpoint.
    unsafe fn find_device(name: Option<&str>) -> std::result::Result<IMMDevice, String> {
        if let Some(n) = name
            .map(str::trim)
            .filter(|n| !n.is_empty() && *n != "default")
        {
            let want = normalize(&strip_card_prefix(n));
            let mut names = Vec::new();
            for dev in unsafe { endpoints() }.map_err(|e| e.to_string())? {
                let got_name = unsafe { friendly_name(&dev) };
                // the enumerated WASAPI name also contains the card prefix
                // "(2- ": we strip it from both sides before comparing
                let got = normalize(&strip_card_prefix(&got_name));
                if !got_name.is_empty() {
                    names.push(got_name);
                }
                if !got.is_empty() && (got.contains(&want) || want.contains(&got)) {
                    return Ok(dev);
                }
            }
            // Unknown explicit name: NO silent fallback to the default endpoint
            // (otherwise we would reconfigure the wrong DAC).
            return Err(format!(
                "périphérique '{n}' introuvable — disponibles : {}",
                names.join(", ")
            ));
        }
        let en = unsafe { enumerator() }.map_err(|e| e.to_string())?;
        unsafe { en.GetDefaultAudioEndpoint(eRender, eMultimedia) }.map_err(|e| e.to_string())
    }

    unsafe fn mix_format_of(dev: &IMMDevice) -> Result<MixFormat> {
        let client: IAudioClient = unsafe { dev.Activate(CLSCTX_ALL, None)? };
        let mix = unsafe { client.GetMixFormat()? };
        let wf: &WAVEFORMATEX = unsafe { &*mix };
        let is_float = wf.wFormatTag == 3
            || (wf.wFormatTag == 0xFFFE
                && unsafe {
                    core::ptr::addr_of!(
                        (*(mix as *const WAVEFORMATEX as *const WAVEFORMATEXTENSIBLE)).SubFormat
                    )
                    .read_unaligned()
                } == SUBTYPE_IEEE_FLOAT);
        let r = MixFormat {
            rate: wf.nSamplesPerSec,
            channels: wf.nChannels,
            bits_per_sample: wf.wBitsPerSample,
            is_float,
        };
        unsafe { CoTaskMemFree(Some(mix as *const _ as *const core::ffi::c_void)) };
        Ok(r)
    }

    pub fn device_mix_format(device_name: Option<&str>) -> Option<MixFormat> {
        let _guard = ComGuard::new().ok()?;
        let dev = unsafe { find_device(device_name) }.ok()?;
        unsafe { mix_format_of(&dev) }.ok()
    }

    pub fn all_mix_formats() -> Vec<(String, MixFormat)> {
        let Ok(_guard) = ComGuard::new() else {
            return Vec::new();
        };
        let mut out = Vec::new();
        if let Ok(devs) = unsafe { endpoints() } {
            for d in devs {
                let name = unsafe { friendly_name(&d) };
                if let Ok(m) = unsafe { mix_format_of(&d) } {
                    out.push((name, m));
                }
            }
        }
        out
    }

    /// Direct write to the MMDevices registry (persists even while the audio
    /// engine is running, but requires admin rights on HKLM). Best-effort.
    unsafe fn write_default_format_registry(dev: &IMMDevice, blob: &[u8]) -> bool {
        use windows::Win32::System::Registry::{
            HKEY_LOCAL_MACHINE, KEY_WRITE, REG_BINARY, REG_OPTION_NON_VOLATILE, RegCloseKey,
            RegCreateKeyExW, RegQueryValueExW, RegSetValueExW,
        };
        const VALUE_NAME: &str = "{f19f064d-082c-4e27-bc73-6882a1bb8e4c},0";
        unsafe {
            let id = match dev.GetId() {
                Ok(p) => p.to_string().unwrap_or_default(),
                Err(_) => return false,
            };
            // GetId() -> "{0.0.0.00000000}.{357f0e79-...}"; the registry key
            // only contains the second GUID (rsplit: the first segment
            // itself contains dots).
            let guid = id.rsplit_once('.').map(|(_, g)| g).unwrap_or(&id);
            let path = windows::core::HSTRING::from(format!(
                "SOFTWARE\\Microsoft\\Windows\\CurrentVersion\\MMDevices\\Audio\\Render\\{guid}\\Properties"
            ));
            let mut hkey = windows::Win32::System::Registry::HKEY::default();
            if RegCreateKeyExW(
                HKEY_LOCAL_MACHINE,
                &path,
                None,
                None,
                REG_OPTION_NON_VOLATILE,
                KEY_WRITE,
                None,
                &mut hkey,
                None,
            )
            .0 != 0
            {
                return false; // not admin: the property store is enough (endpoint at rest)
            }
            // reuse the PROPVARIANT header (8 bytes) of the existing value
            let name = windows::core::HSTRING::from(VALUE_NAME);
            let mut prefix = [0x41u8, 0, 0, 0, 0, 0, 0, 0];
            let mut buf = [0u8; 64];
            let mut len = buf.len() as u32;
            if RegQueryValueExW(
                hkey,
                &name,
                None,
                None,
                Some(buf.as_mut_ptr()),
                Some(&mut len),
            )
            .0 == 0
                && (len as usize) >= 8
            {
                prefix.copy_from_slice(&buf[..8]);
            }
            let mut data = Vec::with_capacity(8 + blob.len());
            data.extend_from_slice(&prefix);
            data.extend_from_slice(blob);
            let ok = RegSetValueExW(hkey, &name, None, REG_BINARY, Some(&data)).0 == 0;
            let _ = RegCloseKey(hkey);
            ok
        }
    }

    pub fn ensure_dop_carrier(
        device_name: Option<&str>,
        dop_rate: u32,
    ) -> std::result::Result<bool, String> {
        let _guard = ComGuard::new().map_err(|e| e.to_string())?;
        unsafe {
            let dev =
                find_device(device_name).map_err(|e| format!("énumération du device: {e}"))?;
            let mix = mix_format_of(&dev).map_err(|e| format!("lecture du mix format: {e}"))?;
            if mix.rate == dop_rate && !mix.is_float && mix.bits_per_sample == 24 {
                return Ok(false);
            }
            let channels = mix.channels.max(2);
            let blob = dop_default_format_bytes(dop_rate, channels);
            let store: IPropertyStore = dev
                .OpenPropertyStore(STGM_READWRITE)
                .map_err(|e| format!("OpenPropertyStore: {e}"))?;
            let pv: PROPVARIANT = InitPropVariantFromBuffer(
                blob.as_ptr() as *const core::ffi::c_void,
                blob.len() as u32,
            )
            .map_err(|e| format!("InitPropVariantFromBuffer: {e}"))?;
            store
                .SetValue(&PKEY_AudioEngine_DeviceFormat, &pv)
                .map_err(|e| format!("SetValue(Default Format {dop_rate} Hz / 24 bits): {e}"))?;
            // best-effort: the audio engine revokes the property while a stream
            // is running on the endpoint; the registry, for its part, persists (if admin).
            let _ = write_default_format_registry(&dev, &blob);
            Ok(true)
        }
    }

    const REG_VALUE_NAME: &str = "{f19f064d-082c-4e27-bc73-6882a1bb8e4c},0";

    /// Reads the persisted "Default Format" from the MMDevices registry
    /// (HKLM read allowed without admin).
    pub fn device_default_format(device_name: Option<&str>) -> Option<MixFormat> {
        use windows::Win32::System::Registry::{
            HKEY_LOCAL_MACHINE, KEY_READ, RegCloseKey, RegOpenKeyExW, RegQueryValueExW,
        };
        let _guard = ComGuard::new().ok()?;
        let dev = unsafe { find_device(device_name) }.ok()?;
        let id = unsafe { dev.GetId().ok()?.to_string().ok()? };
        // GetId() -> "{0.0.0.00000000}.{357f0e79-...}"; the registry key
        // only contains the second GUID (rsplit: the first segment
        // itself contains dots).
        let guid = id.rsplit_once('.').map(|(_, g)| g).unwrap_or(&id);
        let path = windows::core::HSTRING::from(format!(
            "SOFTWARE\\Microsoft\\Windows\\CurrentVersion\\MMDevices\\Audio\\Render\\{guid}\\Properties"
        ));
        unsafe {
            let mut hkey = windows::Win32::System::Registry::HKEY::default();
            if RegOpenKeyExW(HKEY_LOCAL_MACHINE, &path, None, KEY_READ, &mut hkey).0 != 0 {
                return None;
            }
            let name = windows::core::HSTRING::from(REG_VALUE_NAME);
            let mut buf = [0u8; 128];
            let mut len = buf.len() as u32;
            let ok = RegQueryValueExW(
                hkey,
                &name,
                None,
                None,
                Some(buf.as_mut_ptr()),
                Some(&mut len),
            )
            .0 == 0;
            let _ = RegCloseKey(hkey);
            if ok {
                super::parse_waveformatex(&buf[..len as usize])
            } else {
                None
            }
        }
    }

    pub(crate) unsafe fn find_device_by_name(
        name: Option<&str>,
    ) -> std::result::Result<IMMDevice, String> {
        unsafe { find_device(name) }
    }

    pub fn restart_audio_service() -> std::result::Result<String, String> {
        // Elevated restart (UAC): the audio engine then re-adopts the
        // persisted Default Format, without replugging the DAC.
        std::process::Command::new("powershell.exe")
            .args([
                "-NoProfile",
                "-Command",
                "Start-Process -Verb RunAs -WindowStyle Hidden -FilePath powershell.exe -ArgumentList '-NoProfile','-Command','Restart-Service Audiosrv -Force'",
            ])
            .spawn()
            .map(|_| {
                "Demande de redémarrage du service Audio Windows envoyée — validez l'invite UAC.".to_string()
            })
            .map_err(|e| format!("lancement de PowerShell: {e}"))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn format_bytes_pcm24_18_octets() {
        let b = dop_default_format_bytes(176_400, 2);
        assert_eq!(b.len(), 18);
        assert_eq!(u16::from_le_bytes([b[0], b[1]]), 1); // WAVE_FORMAT_PCM
        assert_eq!(u16::from_le_bytes([b[2], b[3]]), 2); // channels
        assert_eq!(u32::from_le_bytes([b[4], b[5], b[6], b[7]]), 176_400);
        assert_eq!(u32::from_le_bytes([b[8], b[9], b[10], b[11]]), 176_400 * 6); // nAvgBytesPerSec
        assert_eq!(u16::from_le_bytes([b[12], b[13]]), 6); // nBlockAlign
        assert_eq!(u16::from_le_bytes([b[14], b[15]]), 24); // wBitsPerSample
        assert_eq!(u16::from_le_bytes([b[16], b[17]]), 0); // cbSize
    }

    #[test]
    fn format_bytes_porteuses_dsd() {
        // DSD64 -> 176400, DSD128 -> 352800, DSD256 -> 705600 (4 channels max)
        for (rate, ch) in [(176_400u32, 2u16), (352_800, 2), (705_600, 4), (44_100, 1)] {
            let b = dop_default_format_bytes(rate, ch);
            assert_eq!(u32::from_le_bytes([b[4], b[5], b[6], b[7]]), rate);
            assert_eq!(u16::from_le_bytes([b[2], b[3]]), ch);
            assert_eq!(u16::from_le_bytes([b[12], b[13]]), ch * 3);
            assert_eq!(
                u32::from_le_bytes([b[8], b[9], b[10], b[11]]),
                rate * ch as u32 * 3
            );
        }
    }

    #[test]
    fn parse_waveformatex_pcm24_176400() {
        // registry blob observed for the iBasso (Default Format 24 bits / 176400 Hz)
        let b = dop_default_format_bytes(176_400, 2);
        let m = parse_waveformatex(&b).expect("parse");
        assert_eq!(m.rate, 176_400);
        assert_eq!(m.channels, 2);
        assert_eq!(m.bits_per_sample, 24);
        assert!(!m.is_float);
        // with the 8-byte PROPVARIANT header in front
        let mut prefixed = vec![0x41u8, 0, 0, 0, 0, 0, 0, 0];
        prefixed.extend_from_slice(&b);
        let m = parse_waveformatex(&prefixed).expect("parse avec prefixe");
        assert_eq!(m.rate, 176_400);
        assert!(!m.is_float);
    }

    #[test]
    fn parse_waveformatex_extensible_float() {
        // WAVEFORMATEXTENSIBLE 32 bits float 48000 Hz (typical mix format)
        let mut b = Vec::new();
        b.extend_from_slice(&0xFFFEu16.to_le_bytes()); // tag extensible
        b.extend_from_slice(&2u16.to_le_bytes()); // channels
        b.extend_from_slice(&48_000u32.to_le_bytes()); // rate
        b.extend_from_slice(&(48_000u32 * 8).to_le_bytes()); // byte rate
        b.extend_from_slice(&8u16.to_le_bytes()); // block align
        b.extend_from_slice(&32u16.to_le_bytes()); // bits
        b.extend_from_slice(&22u16.to_le_bytes()); // cbSize
        b.extend_from_slice(&32u16.to_le_bytes()); // valid bits
        b.extend_from_slice(&0u32.to_le_bytes()); // channel mask
        b.extend_from_slice(&SUBFORMAT_IEEE_FLOAT_LE); // subformat float
        let m = parse_waveformatex(&b).expect("parse extensible");
        assert_eq!(m.rate, 48_000);
        assert_eq!(m.bits_per_sample, 32);
        assert!(m.is_float);
        // garbage -> None
        assert!(parse_waveformatex(&[0u8; 4]).is_none());
        assert!(parse_waveformatex(&[]).is_none());
    }

    #[test]
    fn dop_mismatch_hint_incompatible() {
        // mix float -> hint
        let m = MixFormat {
            rate: 48_000,
            channels: 2,
            bits_per_sample: 32,
            is_float: true,
        };
        let h = dop_mismatch_hint(Some(m), 176_400).expect("hint");
        assert!(h.contains("48000 Hz, 32 bits float"));
        assert!(h.contains("176400"));
        assert!(h.contains("audio-dop-setup"));
        // PCM mix but wrong rate (e.g. Default Format 24/384000) -> hint
        let m = MixFormat {
            rate: 384_000,
            channels: 2,
            bits_per_sample: 24,
            is_float: false,
        };
        assert!(dop_mismatch_hint(Some(m), 176_400).is_some());
        // mix = carrier in 24-bit PCM -> no hint
        let m = MixFormat {
            rate: 176_400,
            channels: 2,
            bits_per_sample: 24,
            is_float: false,
        };
        assert!(dop_mismatch_hint(Some(m), 176_400).is_none());
        // DSD128
        let m = MixFormat {
            rate: 352_800,
            channels: 2,
            bits_per_sample: 24,
            is_float: false,
        };
        assert!(dop_mismatch_hint(Some(m), 352_800).is_none());
        // unknown mix (off Windows) -> no hint
        assert!(dop_mismatch_hint(None, 176_400).is_none());
    }

    #[test]
    fn mix_format_display() {
        let m = MixFormat {
            rate: 48_000,
            channels: 2,
            bits_per_sample: 32,
            is_float: true,
        };
        assert_eq!(format!("{m}"), "48000 Hz, 32 bits float, 2 ch");
        let m = MixFormat {
            rate: 176_400,
            channels: 2,
            bits_per_sample: 24,
            is_float: false,
        };
        assert_eq!(format!("{m}"), "176400 Hz, 24 bits PCM, 2 ch");
    }

    #[test]
    fn matching_nom_cpal_vs_wasapi() {
        // on the WASAPI side, the enumerated friendly name ALSO contains the
        // card prefix: "Headphones (2- iBasso-DC03-Pro)"
        let cpal = "Casque (2- iBasso-DC03-Pro)";
        let wasapi = "Casque (2- iBasso-DC03-Pro)";
        let want = normalize(&strip_card_prefix(cpal));
        let got = normalize(&strip_card_prefix(wasapi));
        assert_eq!(want, got);
        assert!(got.contains(&want) || want.contains(&got));
        // without stripping on the enumerated side, the prefix "2- " would prevent
        // the match (regression: find_device returned "not found"
        // for a name yet present in the list)
        let got_sans_strip = normalize(wasapi);
        assert!(!got_sans_strip.contains(&want) && !want.contains(&got_sans_strip));
        // other devices must not match
        assert!(
            !normalize(&strip_card_prefix(
                "Voicemeeter In 3 (VB-Audio Voicemeeter VAIO)"
            ))
            .contains(&want)
        );
    }

    #[cfg(not(target_os = "windows"))]
    #[test]
    fn stubs_hors_windows() {
        assert!(device_mix_format(Some("x")).is_none());
        assert!(all_mix_formats().is_empty());
        assert_eq!(ensure_dop_carrier(Some("x"), 176_400), Ok(false));
    }
}
