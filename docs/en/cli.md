# CLI reference

Auris ships as a **single binary** with subcommands. Every output block below was
**captured from a real run** of a `nightly` build — not retyped.

## `auris --help`

```text
Lecteur audiophile cross-plateforme (style Volumio) en Rust

Usage: auris [COMMAND]

Commands:
  serve            Start the server (web UI + player). Default command
  update           Check and apply an update from GitHub
  audio-devices    List detected audio output devices (DACs)
  audio-dop-setup  On Windows, writes the DAC's WASAPI "Default Format" as 24-bit PCM at the DoP carrier so .dsf files play in native DoP. Run while idle (no playback), then replug the DAC or restart the Windows audio service for the engine to adopt the format
  usb-devices      List detected removable disks (USB sticks, external drives)
  shortcut         Install a Desktop shortcut + a Windows startup launch
  version          Print the version
  help             Print this message or the help of the given subcommand(s)

Options:
  -h, --help     Print help
  -V, --version  Print version
```

## `auris serve --help`

```text
Start the server (web UI + player). Default command

Usage: auris serve [OPTIONS]

Options:
      --port <PORT>          Port of the web UI [env: AURIS_PORT=] [default: 3000] [env: AURIS_PORT=]
      --host <HOST>          Listen address [env: AURIS_HOST=] [default: 0.0.0.0] [env: AURIS_HOST=]
      --data-dir <DATA_DIR>  Data directory (library, config) [env: AURIS_DATA_DIR=] [env: AURIS_DATA_DIR=]
      --device <DEVICE>      DAC name to use (see `auris audio-devices`) [env: AURIS_DEVICE=] [env: AURIS_DEVICE=]
      --volume <VOLUME>      Initial volume 0-100 [env: AURIS_VOLUME=] [default: 80] [env: AURIS_VOLUME=]
      --no-auto-update       Disable the automatic update [env: AURIS_AUTO_UPDATE=] [env: AURIS_AUTO_UPDATE=]
      --no-open              Do not open the browser automatically at startup [env: AURIS_NO_OPEN=] [env: AURIS_NO_OPEN=]
  -h, --help                 Print help
```

Every option also has an environment-variable equivalent (shown by clap as
`[env: ...]`).

## `auris serve` — real startup log

Captured with `auris serve --port 4199 --data-dir /tmp/auris-cli-demo` (ANSI
colors stripped):

```text
2026-12-09T14:20:00.180745Z  INFO auris::app: config créée: /tmp/auris-cli-demo/config.toml
2026-12-09T14:20:00.180765Z  INFO auris::app: data-dir: /tmp/auris-cli-demo
2026-12-09T14:20:00.181289Z  INFO auris::app: 4 source(s) configurée(s)
2026-12-09T14:20:00.181948Z  INFO auris::app: bibliothèque: 0 pistes indexées
2026-12-09T14:20:00.183395Z  INFO auris_web::mpd: serveur MPD: 0.0.0.0:6600
2026-12-09T14:20:00.185446Z  INFO auris_web: interface web: http://0.0.0.0:4199
```

How to read it: config file path → data-dir → number of configured sources →
indexed library size (0 on first launch) → MPD server (for Subsonic-compatible
clients) → web UI URL to open.

## `auris version`

```text
auris 0.9.0 (nightly-164-g9910b0d-dirty, build 2026-12-09 14:18 UTC)
```

The string embeds the **channel** (`nightly`), the `git describe` and the build
timestamp — paste it in every bug report (see [Report a bug](BUG_REPORTING.md)).

## `auris audio-devices`

```text
  Discard all samples (playback) or generate zero samples (capture)
    taux: [1, 4294967295]
    I24 (DoP/DSD): true  f32: true  canaux max: 64
```

Lists the OS output devices with their supported sample rates and DoP
capability (`I24 (DoP/DSD): true` = the device can carry a DSD stream as DoP).
On a machine without a DAC (VM, WSL, CI) you only get the null device
("Discard all samples") — that is expected. Use `--device "<name>"` to target a
real DAC (names come from this command).

## Other subcommands

| Command | Platform | What it does |
|---|---|---|
| `auris update` | all | Check + apply an update from GitHub releases — see [Updates](howto-updates.md) |
| `auris audio-dop-setup` | Windows | Writes the DAC's WASAPI "Default Format" as 24-bit PCM at the DoP carrier so `.dsf` files play in native DoP. Run while idle, then replug the DAC or restart the Windows audio service |
| `auris usb-devices` | all | List removable disks (USB sticks, external drives) known to the OS |
| `auris shortcut` | Windows | Install a Desktop shortcut + a startup launch |

## Environment variables

| Variable | Equivalent option | Default |
|---|---|---|
| `AURIS_PORT` | `--port` | `3000` |
| `AURIS_HOST` | `--host` | `0.0.0.0` |
| `AURIS_DATA_DIR` | `--data-dir` | OS data dir + `/auris` (`/var/lib/auris` under the systemd service, `~/.local/share/auris` as a user, Roaming AppData on Windows) |
| `AURIS_DEVICE` | `--device` | system default device |
| `AURIS_VOLUME` | `--volume` | `80` |
| `AURIS_AUTO_UPDATE` | `--no-auto-update` | update enabled |
| `AURIS_NO_OPEN` | `--no-open` | browser opens at startup |
| `AURIS_YTDLP` | — | path of the `yt-dlp` binary used by the YouTube source |
| `AURIS_ARCHIVE_API` | — | archive.org API base of the Internet Archive source (local mock in tests) |

The same variables are read under systemd / Docker / Yunohost, e.g.
`Environment="AURIS_PORT=3000"` in the unit file.
