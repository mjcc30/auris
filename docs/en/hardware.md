# Hardware remote control: GPIO buttons & IR receiver (#43)

Auris can be controlled with **physical buttons** (Raspberry Pi GPIO) and
an **infrared remote** (receiver + lircd), old-school style —
without opening the web interface.

| Interface | Platform | Mechanism |
|---|---|---|
| GPIO buttons | Linux only (`/dev/gpiochip*`) | GPIO chardev ioctl |
| IR receiver | Unix (lircd socket) | socket `/run/lirc/lircd` |

Without configuration, nothing is enabled: no pin is reserved, no
thread is started.

## Available actions

`play_pause`, `play`, `pause`, `stop`, `next`, `prev`, `volume_up`,
`volume_down` (by steps of 5, capped at `playback.max_volume`), `mute`.

## Configuration

In `config.toml` (Auris data-dir), section `[settings.hardware]`:

```toml
[settings.hardware]
gpio_chip = "gpiochip0"            # /dev/gpiochip0
lirc_socket = "/run/lirc/lircd"    # lircd socket

# Button between pin BCM 17 and GND (internal pull-up)
[[settings.hardware.gpio_buttons]]
pin = 17
action = "play_pause"
pull = "up"                        # up (default) | down | none

[[settings.hardware.gpio_buttons]]
pin = 27
action = "next"

[[settings.hardware.gpio_buttons]]
pin = 22
action = "volume_up"

[[settings.hardware.gpio_buttons]]
pin = 23
action = "volume_down"

# IR remote (lircd key names, `irrecord` to list them)
[[settings.hardware.ir_keys]]
key = "KEY_PLAY"
action = "play_pause"

[[settings.hardware.ir_keys]]
key = "KEY_NEXTSONG"
action = "next"

[[settings.hardware.ir_keys]]
key = "KEY_PREVIOUSSONG"
action = "prev"

[[settings.hardware.ir_keys]]
key = "KEY_VOLUMEUP"
action = "volume_up"

[[settings.hardware.ir_keys]]
key = "KEY_VOLUMEDOWN"
action = "volume_down"

[[settings.hardware.ir_keys]]
key = "KEY_MUTE"
action = "mute"
```

- `pull = "up"` (default): button between the pin and **GND**, internal pull-up.
- `pull = "down"`: button between the pin and **3.3 V**, internal pull-down.
- `pull = "none"`: no internal bias (external resistor required).
- IR key names are **case-insensitive** (`key_play` = `KEY_PLAY`).

Restart Auris after modifying (the workers read the config at startup).

## GPIO: wiring and permissions

Typical wiring (push button):

```
GPIO17 (physical pin 11) ──┬── button ── GND
                           │
                           └── (internal pull-up, pull = "up")
```

The user running Auris must be able to open `/dev/gpiochip0`:

```bash
sudo usermod -aG gpio $USER    # then log out/in
# or a persistent udev rule:
echo 'SUBSYSTEM=="gpio", MODE="0660", GROUP="gpio"' | sudo tee /etc/udev/rules.d/99-gpio.rules
sudo udevadm control --reload-rules
```

Pins use **BCM numbering** (GPIO17 = physical pin 11).
Edge detection with a 50 ms debounce; an error (missing chip) is retried every 2 s, so a HAT hot-plugged is tolerated.

### Alternative without lircd: `gpio-key` overlay

For a play/pause button without any Auris config, the Device Tree overlay is enough:

```ini
# /boot/firmware/config.txt (or /boot/config.txt)
dtoverlay=gpio-key,gpio=17,active_low=1,gpio_pull=up,label=play-pause,keycode= KEY_PLAY
```

The kernel then injects a keyboard key; Auris receives it via lirc/evdev
without a `gpio_buttons` section.

## IR: install lircd

```bash
sudo apt install lirc
sudo systemctl enable --now lircd
# choose the remote (or use irrecord to create it)
sudo irrecord -d /dev/lirc0 -f /etc/lirc/lircd.conf
sudo systemctl restart lircd
# check that lines arrive on the socket:
sudo socat - UNIX-CONNECT:/run/lirc/lircd
# press a key -> "0000000000fe807f 00 KEY_PLAY <remote>"
```

Auris connects to `/run/lirc/lircd` (modifiable via `lirc_socket`) and reacts only to **initial presses** (`repeat == 0`): the remote's automatic repeats are ignored. If lircd is not running, Auris retries the connection every 2 s.

## Troubleshooting

| Symptom | Likely cause |
|---|---|
| `IR: connexion à /run/lirc/lircd impossible` | lircd not installed/running, or socket elsewhere (`lirc_socket`) |
| `GPIO: /dev/gpiochip0: Permission denied` | add the user to the `gpio` group |
| `GPIO: ... Invalid argument` | invalid BCM pin or already reserved (another service) |
| Nothing happens | check the logs (`auris serve --log-level debug`): each press logs `IR: KEY_... -> action` or `GPIO: broche N -> action` |
