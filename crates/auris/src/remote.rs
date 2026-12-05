//! Hardware remote control: GPIO buttons (Raspberry Pi / gpiochip) and
//! infrared receiver via lircd — issue #43.
//!
//! - IR: connect to the lircd Unix socket (`/run/lirc/lircd` by default) and
//!   read lines `<hex> <repeat> <key> <remote>`; only initial presses
//!   (repeat == 0) trigger the action mapped in
//!   `[settings.hardware.ir_keys]`.
//! - GPIO: Linux only. Open `/dev/<gpio_chip>` then ioctl
//!   `GPIO_GET_LINEHANDLE_IOCTL` per pin, periodic polling via
//!   `GPIOHANDLE_GET_LINE_VALUES_IOCTL`, edge detection with debounce
//!   of 50 ms. The BCM pin -> action mapping is in
//!   `[settings.hardware.gpio_buttons]`.
//!
//! With no configuration (empty section), no thread is spawned.

#[cfg(unix)]
use std::time::Duration;

use auris_core::settings::HardwareSettings;
#[cfg(any(unix, test))]
use auris_core::settings::{GpioPull, RemoteAction};
#[cfg(any(unix, test))]
use auris_core::PlayStatus;
use auris_player::PlayerEngine;

/// Volume step for a volume +/- pulse (#43).
#[cfg(any(unix, test))]
const VOLUME_STEP: u8 = 5;
/// Debounce of a GPIO button: confirmation delay after the edge (#43).
#[cfg(target_os = "linux")]
const GPIO_DEBOUNCE: Duration = Duration::from_millis(50);
/// GPIO lines polling period (#43).
#[cfg(target_os = "linux")]
const GPIO_POLL: Duration = Duration::from_millis(10);
/// Delay before reconnecting to lircd after an error (#43).
#[cfg(unix)]
const IR_RECONNECT: Duration = Duration::from_secs(2);

/// Applies a remote-control action to the playback engine (#43).
#[cfg(any(unix, test))]
#[cfg_attr(not(unix), allow(dead_code))] // used by the unix workers; tested everywhere
pub fn apply_action(eng: &PlayerEngine, action: RemoteAction) {
    match action {
        RemoteAction::PlayPause => match eng.state().status {
            PlayStatus::Paused => eng.resume(),
            PlayStatus::Playing => eng.pause(),
            PlayStatus::Stopped => resume_stopped(eng),
        },
        RemoteAction::Play => {
            if eng.state().status == PlayStatus::Stopped {
                resume_stopped(eng);
            } else {
                eng.resume();
            }
        }
        RemoteAction::Pause => eng.pause(),
        RemoteAction::Stop => eng.stop(),
        RemoteAction::Next => eng.next(),
        RemoteAction::Prev => eng.prev(),
        RemoteAction::VolumeUp => {
            let st = eng.state();
            eng.set_volume(
                st.volume
                    .saturating_add(VOLUME_STEP)
                    .min(st.max_volume.min(100)),
            );
        }
        RemoteAction::VolumeDown => {
            let st = eng.state();
            eng.set_volume(st.volume.saturating_sub(VOLUME_STEP));
        }
        RemoteAction::Mute => {
            let st = eng.state();
            eng.set_muted(!st.muted);
        }
    }
}

/// Resumes playback of a stopped queue: replays the current track (#43).
#[cfg(any(unix, test))]
#[cfg_attr(not(unix), allow(dead_code))]
fn resume_stopped(eng: &PlayerEngine) {
    let st = eng.state();
    if let Some(i) = st.queue_index {
        eng.play_queue_index(i);
    }
}

/// Parses a lircd socket line: `<hex16> <repeat-hex> <KEY> <remote>`.
/// Returns `(key, repeat)`; `repeat == 0` = initial press, `> 0` =
/// auto-repeat (ignored by the caller). `None` if malformed.
#[cfg(any(unix, test))]
#[cfg_attr(not(unix), allow(dead_code))] // parsed by the unix IR loop; tested everywhere
pub fn parse_lirc_line(line: &str) -> Option<(String, u32)> {
    let mut it = line.split_whitespace();
    let _send_hex = it.next()?;
    let rep = it.next()?;
    let key = it.next()?;
    let _remote = it.next()?;
    // lircd emits the repeat count in hexadecimal (sometimes decimal)
    let repeat = u32::from_str_radix(rep, 16)
        .or_else(|_| rep.parse::<u32>())
        .ok()?;
    Some((key.to_string(), repeat))
}

/// Logical "pressed" level of a button. With pull-up the button pulls the
/// pin to ground (low level = pressed); with pull-down (or no bias,
/// external pull) it is the opposite (#43).
#[cfg(any(unix, test))]
#[cfg_attr(not(unix), allow(dead_code))] // used by the linux GPIO worker; tested everywhere
pub fn pressed_level(raw_high: bool, pull: GpioPull) -> bool {
    match pull {
        GpioPull::Up => !raw_high,
        GpioPull::Down | GpioPull::None => raw_high,
    }
}

/// Spawns the hardware workers according to the configuration (#43). With no
/// buttons or IR keys configured, does nothing.
pub fn spawn(eng: PlayerEngine, hw: &HardwareSettings) {
    if !hw.ir_keys.is_empty() {
        let eng = eng.clone();
        let keys = hw.ir_keys.clone();
        let socket = hw.lirc_socket.clone();
        let spawned = std::thread::Builder::new()
            .name("auris-ir".into())
            .spawn(move || ir_loop(eng, socket, keys))
            .is_ok();
        if !spawned {
            tracing::warn!("IR: impossible de spawner le thread lircd");
        }
    }
    if !hw.gpio_buttons.is_empty() {
        #[cfg(target_os = "linux")]
        {
            let eng = eng.clone();
            let chip = hw.gpio_chip.clone();
            let buttons = hw.gpio_buttons.clone();
            let spawned = std::thread::Builder::new()
                .name("auris-gpio".into())
                .spawn(move || gpio::gpio_loop(eng, chip, buttons))
                .is_ok();
            if !spawned {
                tracing::warn!("GPIO: impossible de spawner le thread gpiochip");
            }
        }
        #[cfg(not(target_os = "linux"))]
        {
            let _ = eng;
            tracing::warn!("GPIO: boutons configurés mais non supportés hors Linux (#43)");
        }
    }
}

/// IR loop: reads the lircd socket continuously, reconnects every 2 s in
/// case of error (lircd not started yet, socket missing, etc.) — #43.
#[cfg(unix)]
fn ir_loop(eng: PlayerEngine, socket: String, keys: Vec<auris_core::settings::IrKey>) {
    use std::io::{BufRead, BufReader};
    use std::os::unix::net::UnixStream;

    loop {
        match UnixStream::connect(&socket) {
            Ok(stream) => {
                tracing::info!("IR: connecté au socket lircd {socket}");
                let mut reader = BufReader::new(stream);
                let mut line = String::new();
                loop {
                    line.clear();
                    match reader.read_line(&mut line) {
                        Ok(0) => {
                            tracing::warn!("IR: lircd a fermé la connexion");
                            break;
                        }
                        Ok(_) => {
                            if let Some((key, repeat)) = parse_lirc_line(line.trim()) {
                                if repeat != 0 {
                                    continue; // auto-repeat: ignored
                                }
                                if let Some(action) = keys
                                    .iter()
                                    .find(|k| k.key.eq_ignore_ascii_case(&key))
                                    .map(|k| k.action)
                                {
                                    tracing::info!("IR: {key} -> {}", action.as_str());
                                    apply_action(&eng, action);
                                }
                            }
                        }
                        Err(e) => {
                            tracing::warn!("IR: erreur de lecture: {e}");
                            break;
                        }
                    }
                }
            }
            Err(e) => {
                tracing::warn!("IR: connexion à {socket} impossible: {e}");
            }
        }
        std::thread::sleep(IR_RECONNECT);
    }
}

#[cfg(not(unix))]
fn ir_loop(_eng: PlayerEngine, _socket: String, _keys: Vec<auris_core::settings::IrKey>) {
    tracing::warn!("IR: socket lircd non supporté sur cette plateforme (#43)");
}

/// GPIO monitoring via Linux chardev (`/dev/gpiochip*`) — Linux only,
/// compiled only on Linux (#43).
#[cfg(target_os = "linux")]
mod gpio {
    use super::{apply_action, pressed_level, PlayerEngine, GPIO_DEBOUNCE, GPIO_POLL};
    use auris_core::settings::{GpioButton, GpioPull, RemoteAction};
    use std::fs::OpenOptions;
    use std::os::unix::io::AsRawFd;
    use std::time::Duration;

    // ioctl chardev GPIO (uapi linux/gpio.h)
    const GPIO_GET_LINEHANDLE_IOCTL: libc::c_ulong = 0xC16C_B404;
    const GPIOHANDLE_GET_LINE_VALUES_IOCTL: libc::c_ulong = 0xC040_B408;

    const LINE_FLAG_INPUT: u32 = 0x01;
    const LINE_FLAG_BIAS_PULL_UP: u32 = 0x20;
    const LINE_FLAG_BIAS_PULL_DOWN: u32 = 0x40;
    const LINE_FLAG_BIAS_DISABLED: u32 = 0x80;

    #[repr(C)]
    struct GpiohandleRequest {
        lineoffsets: [u32; 64],
        flags: u32,
        default_values: [u8; 64],
        consumer_label: [u8; 32],
        lines: u32,
        fd: u32,
    }

    #[repr(C)]
    struct GpiohandleData {
        values: [u8; 64],
    }

    /// GPIO line descriptor; closed cleanly on drop.
    struct LineHandle {
        fd: libc::c_int,
    }

    impl Drop for LineHandle {
        fn drop(&mut self) {
            unsafe {
                libc::close(self.fd);
            }
        }
    }

    /// Main GPIO loop: on error (chip missing, etc.),
    /// retries every 2 s to tolerate a hot-plugged device.
    pub fn gpio_loop(eng: PlayerEngine, chip: String, buttons: Vec<GpioButton>) {
        let path = format!("/dev/{chip}");
        loop {
            match run_gpio(&eng, &path, &buttons) {
                Ok(()) => tracing::info!("GPIO: surveillance de {path} terminée"),
                Err(e) => tracing::warn!("GPIO: {path}: {e} — nouvelle tentative dans 2 s"),
            }
            std::thread::sleep(Duration::from_secs(2));
        }
    }

    fn run_gpio(eng: &PlayerEngine, path: &str, buttons: &[GpioButton]) -> std::io::Result<()> {
        let file = OpenOptions::new().read(true).write(true).open(path)?;
        let chip_fd = file.as_raw_fd();

        // one line (handle) per configured button
        let mut handles: Vec<(u32, GpioPull, RemoteAction, LineHandle)> = Vec::new();
        for b in buttons {
            let mut req = GpiohandleRequest {
                lineoffsets: [0; 64],
                flags: LINE_FLAG_INPUT
                    | match b.pull {
                        GpioPull::Up => LINE_FLAG_BIAS_PULL_UP,
                        GpioPull::Down => LINE_FLAG_BIAS_PULL_DOWN,
                        GpioPull::None => LINE_FLAG_BIAS_DISABLED,
                    },
                default_values: [0; 64],
                consumer_label: [0; 32],
                lines: 1,
                fd: u32::MAX, // -1: the kernel fills in the fd
            };
            req.lineoffsets[0] = b.pin;
            let label = b"auris";
            req.consumer_label[..label.len()].copy_from_slice(label);
            let ret = unsafe { libc::ioctl(chip_fd, GPIO_GET_LINEHANDLE_IOCTL, &mut req) };
            if ret < 0 {
                return Err(std::io::Error::last_os_error());
            }
            tracing::info!(
                "GPIO: broche BCM {} surveillée ({})",
                b.pin,
                b.action.as_str()
            );
            handles.push((
                b.pin,
                b.pull,
                b.action,
                LineHandle {
                    fd: req.fd as libc::c_int,
                },
            ));
        }

        // periodic polling + edge detection with debounce
        let mut prev: Vec<bool> = handles.iter().map(|_| false).collect();
        loop {
            for (i, (pin, pull, action, handle)) in handles.iter().enumerate() {
                let pressed = read_pressed(handle.fd, *pull);
                if pressed.is_none() {
                    continue;
                }
                let pressed = pressed.unwrap();
                if pressed && !prev[i] {
                    // debounce: we re-read 50 ms later before validating
                    std::thread::sleep(GPIO_DEBOUNCE);
                    if read_pressed(handle.fd, *pull) == Some(true) {
                        tracing::info!("GPIO: broche {pin} -> {}", action.as_str());
                        apply_action(eng, *action);
                    }
                }
                prev[i] = pressed;
            }
            std::thread::sleep(GPIO_POLL);
        }
    }

    /// Reads a line's state and converts it to "pressed" according to the pull.
    fn read_pressed(line_fd: libc::c_int, pull: GpioPull) -> Option<bool> {
        let mut data = GpiohandleData { values: [0; 64] };
        let ret = unsafe { libc::ioctl(line_fd, GPIOHANDLE_GET_LINE_VALUES_IOCTL, &mut data) };
        if ret < 0 {
            return None;
        }
        Some(pressed_level(data.values[0] != 0, pull))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn lirc_ligne_standard() {
        let (key, rep) = parse_lirc_line("0000000000fe807f 00 KEY_PLAY Sony_RMT").unwrap();
        assert_eq!(key, "KEY_PLAY");
        assert_eq!(rep, 0);
        // auto-repeat (repeat > 0)
        let (key, rep) = parse_lirc_line("0000000000fe807f 01 KEY_PLAY Sony_RMT").unwrap();
        assert_eq!(key, "KEY_PLAY");
        assert_eq!(rep, 1);
        // hexadecimal with letters
        let (_, rep) = parse_lirc_line("00000000deadbeef 0a KEY_VOLUMEUP rc6").unwrap();
        assert_eq!(rep, 10);
        // decimal accepted as fallback
        let (_, rep) = parse_lirc_line("00000000deadbeef 03 KEY_X r").unwrap();
        assert_eq!(rep, 3);
    }

    #[test]
    fn lirc_lignes_invalides() {
        assert!(parse_lirc_line("").is_none());
        assert!(parse_lirc_line("0000000000fe807f 00 KEY_PLAY").is_none()); // no remote
        assert!(parse_lirc_line("0000000000fe807f zz KEY_PLAY r").is_none()); // unreadable repeat
        assert!(parse_lirc_line("hello world").is_none());
    }

    #[test]
    fn gpio_niveau_appuye() {
        // pull-up: button between pin and GND -> low level = pressed
        assert!(pressed_level(false, GpioPull::Up));
        assert!(!pressed_level(true, GpioPull::Up));
        // pull-down: button between pin and 3.3V -> high level = pressed
        assert!(pressed_level(true, GpioPull::Down));
        assert!(!pressed_level(false, GpioPull::Down));
        // no bias (external pull): high = pressed
        assert!(pressed_level(true, GpioPull::None));
    }

    #[test]
    fn action_serialisee_en_snake_case() {
        assert_eq!(
            serde_json::to_string(&RemoteAction::PlayPause).unwrap(),
            "\"play_pause\""
        );
        assert_eq!(
            serde_json::to_string(&RemoteAction::VolumeUp).unwrap(),
            "\"volume_up\""
        );
        assert_eq!(RemoteAction::Next.as_str(), "next");
    }
}
