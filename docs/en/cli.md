# CLI reference

Auris ships as a **single binary** with subcommands. Every output block below was
**captured from a real run** of a `nightly` build — not retyped.

## `auris --help`

```text
Lecteur audiophile cross-plateforme (style Volumio) en Rust

Usage: auris [COMMAND]

Commands:
  serve            Start the server (web UI + player). Default command
  status           Show whether the server runs (exit code 0) or is stopped (3)
  start            Start the installed service, or a detached server when there is none
  stop             Stop the server cleanly
  restart          Stop the server, then start it again
  reload           Re-read config.toml without interrupting playback
  logs             Print the last lines of the server log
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

## Manage the running server

These commands act on a server that is already running, whether it was started
by systemd, by hand or at Windows startup. They must run on the same machine.

| Command | What it does |
|---|---|
| `auris status` | Running or stopped, version, uptime, address and port, service |
| `auris start [--open]` | Starts the installed service; without one, starts `auris serve` detached from the terminal. Does nothing when the server already runs; `--open` opens its page in the browser either way |
| `auris stop` | Stops the server cleanly: the queue is saved, the managed `tailscaled` is stopped |
| `auris restart` | Stops the server, then starts it again. A server started by hand gets the options it was started with |
| `auris reload` | Reads `config.toml` again without restarting: playback goes on |
| `auris logs [-f] [-n N]` | Last `N` lines of the log (50 by default); `-f` keeps printing new ones |

### Which server

| Option | Variable | Default |
|---|---|---|
| `--port` | `AURIS_PORT` | the port the server runs on, else `port` in `config.toml`, else `3000`. Not with `--data-dir`, see below |
| `--data-dir` | `AURIS_DATA_DIR` | OS data dir + `/auris` |
| `--token` | `AURIS_TOKEN` | `access_token` in `config.toml` |

With several servers on one machine, pass the `--port` or the `--data-dir` of
the one you mean. `auris logs` reads a file of the data directory, so it needs
`--data-dir` rather than `--port`.

A running server writes its address in `server.addr`, in its data directory.
With `--data-dir` and no `--port`, only that address is used: when no server
runs on this directory, the commands say so and never act on another server
that happens to use the same port.

Prefer `AURIS_TOKEN` to `--token`: other users of the machine can see the
options of a running command.

### Exit codes

| Code | Meaning |
|---|---|
| `0` | Done. `status`: the server runs. `start`, `stop`: also when there was nothing to do |
| `1` | Failed; the reason is printed |
| `2` | Unknown command or option |
| `3` | `status`, `reload`: the server is not running |

`start`, `stop`, `restart` and `logs` return the exit code of `systemctl` or
`journalctl` when they hand the work to them.

### With systemd

When `auris.service` is installed (system unit, or user unit in
`systemctl --user`), `start`, `stop` and `restart` go through `systemctl`, and
`logs` through `journalctl`. A system unit needs the usual rights:
`sudo auris restart`. The service is left alone when `--port` or `--data-dir`
names another server, even one with the same port in its `config.toml`.

When the journal gives no line (empty, or closed to your user), `auris logs`
reads `logs/auris.log` in the data directory of the unit instead, and fails when
there is nothing there either.

`status` and `reload` always talk to the server itself. The `config.toml` of a
system service is only readable by its own user: if an access token is set, use
`sudo auris reload`, or `AURIS_TOKEN`.

### Restart without systemd

- `auris restart` checks `config.toml` first: when it is invalid, the server
  keeps running and the command says why. To check the file of a server that
  does not use the default data directory, pass `--data-dir`, not `--port`.
- The new server gets the options of the old one, but the environment of the
  terminal `auris restart` is typed in. `AURIS_AUDIO_EXCLUSIVE`,
  `AURIS_UPDATE_CHANNEL` and `AURIS_AUTO_UPDATE` are not passed on: when only the
  old server had them, they are lost. Set them again in that terminal, or
  better, set `audio_exclusive`, `update_channel` and `auto_update` in
  `config.toml`.

### What `auris reload` applies

```text
applied:
  settings.playback.max_volume
  sources.nas
restart required (`auris restart`):
  port
```

- **Applied live**: the `[settings]` section, the sources and
  `update_channel`. A source that did not change keeps its connections.
- **Restart required**: everything else, among which `port`, `host`,
  `data_dir`, `audio_device`, `audio_exclusive`, `output_mode`, `volume` (the
  volume at startup), `mpd_port`, `power_control`, and the GPIO and infrared
  remotes in `[settings.hardware]`. They are listed, never applied silently.
- A missing or invalid `config.toml` changes nothing, and the command says why.
- A Spotify Connect speaker that already runs keeps its configuration until it
  is started again.
- After changing `access_token` in the file, the server still expects the
  previous one: pass it once with `AURIS_TOKEN`.

### Who may stop the server

`stop` and `reload` use two routes of the server that only answer to the
command line of the same machine. They refuse any other machine, web pages
(even the Auris UI), and requests that carry the headers of a proxy. A reverse
proxy on the same machine that adds no such header cannot be told apart from
the command line: set an [access token](REMOTE-ACCESS.md) when Auris is behind
one.

The server must therefore listen on a loopback address: `127.0.0.1`, or
`0.0.0.0` (the default) for every address. With `host` set to one address of the
network, such as `192.168.1.10` or a Tailscale address, `auris status` works,
but `reload` is refused, and so are `stop` and `restart` for a server without a
systemd service. End such a server with Ctrl-C or by stopping its process.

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
| `AURIS_TOKEN` | `--token` (control commands) | `access_token` in `config.toml` |
| `AURIS_YTDLP` | — | path of the `yt-dlp` binary used by the YouTube source |
| `AURIS_ARCHIVE_API` | — | archive.org API base of the Internet Archive source (local mock in tests) |
| `AURIS_LIBRARY_STORE` | — | for tests, temporary: `sqlite` converts the library to SQLite at the next start and keeps the old folder. Not set: nothing changes |

The same variables are read under systemd / Docker / Yunohost, e.g.
`Environment="AURIS_PORT=3000"` in the unit file.
