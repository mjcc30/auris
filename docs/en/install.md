# Install Auris

> **Release channel (#285):** the `.deb`, `.rpm` and flatpak packages come with v0.9.1, the first stable release; the nightly holds none. The [Windows installer](#windows-installer-exe-inno-setup) is already in the nightly. `install.sh` installs the latest stable release. It installs the rolling **`nightly`** prerelease, rebuilt every night from `main`, with `--nightly` or while no stable release exists.

## Install script (Linux)

`install.sh` knows the Linux builds only: x86_64, aarch64 and 32-bit ARM (armv7).
On Windows, use the [Windows installer](#windows-installer-exe-inno-setup); on macOS, a
[standalone binary](#standalone-binaries-linux-macos-windows).
The Homebrew and winget packages are not published yet.

```bash
# for your account only, no root:
curl -fsSL https://raw.githubusercontent.com/mjcc30/auris/main/install.sh | bash
# for the whole machine, as root:
curl -fsSL https://raw.githubusercontent.com/mjcc30/auris/main/install.sh | sudo bash
```

Without `--user` or `--system`, the account that runs the script decides: root does
the system install, any other account the user install (#1041).

For the nightly, use these commands instead, also each time you run the script again to
stay on it: without `--nightly`, you get the latest stable release.

```bash
# for your account only, no root:
curl -fsSL https://raw.githubusercontent.com/mjcc30/auris/main/install.sh | bash -s -- --nightly
# for the whole machine, as root:
curl -fsSL https://raw.githubusercontent.com/mjcc30/auris/main/install.sh | sudo bash -s -- --nightly
```

| Mode | Binary | Data | Service | Update |
|---|---|---|---|---|
| `--user` | `~/.local/bin/auris` | `~/.local/share/auris` | `systemctl --user` (unit `~/.config/systemd/user/auris.service`, linger recommended on headless) | from the web UI or with `auris update`, no `sudo` |
| `--system` | `/usr/local/bin/auris` | `/var/lib/auris` | `auris.service`, runs as the `auris` user, starts at boot | from the web UI (needs `sudo` and `curl`), or run the install command again: your `config.toml` is kept, with a dated copy |

In a user install the binary replaces itself (#422): it checks the SHA-256 of the
download against the official `checksums-<triple>.txt`, restores the old binary
(`auris.old`) on failure, and deletes `auris.old` at the next start. In a system
install, a [root helper](PACKAGING.md#self-update-from-the-settings-ui-system-installs-309)
does it after its own check. The script, the `.deb`, the `.rpm` and the disk images
install this helper.

**A system install of 0.9.1 or older has no helper: update it by hand once**, with the
new package or by running the script again (#984).

The ARM programs of 0.9.1 and 0.9.2 need Debian 13 or Raspberry Pi OS 13; from 0.9.3,
Debian 12 is enough (#1223).

### Uninstall

```bash
curl -fsSLO https://raw.githubusercontent.com/mjcc30/auris/main/uninstall.sh
bash uninstall.sh          # user install
sudo bash uninstall.sh     # system install
```

The script removes the service and the binary, and keeps your data. With
`--purge` it also deletes, without asking:

- system install: the whole `/var/lib/auris` folder (settings, library index,
  covers, playlists, favorites, and any other file you put there) and the
  `auris` user, unless that account was there before Auris (its home is another
  folder);
- user install: the whole `~/.local/share/auris` folder.

Your music folders elsewhere are not touched. Copy the data folder first if you
may want it back.

## First launch — 3 steps (tutorial)

Whatever the install method, the first launch is the same. Each step shows
**what to do** and **what you should see**.

### Step 1 — add a source

Web UI → **Sources** → button **“Add a source”**: a modal opens with one
tab per source type (local folder, USB, NAS SMB/CIFS, radio, YouTube…).

![Add-source modal](../assets/screenshot-sources-add-modal.png)

Fill the tab matching your setup (NAS IP + share + credentials, or a local
path), then click **Add source**. The source appears in the sidebar under
**Vos sources** with a health dot (green = reachable).

![Sources view](../assets/screenshot-sources.png)

### Step 2 — scan

In the **Sources** view, press **“Scan this source”**. The library fills in
the background — an empty library on first launch is normal; steps 1 + 2 fix it.

### Step 3 — play

Open **Browse**, click your source, pick an album or a track, press play (or
**“Play all”**). The player bar at the bottom shows the current track, the
real format badge (e.g. `FLAC · 44.1K · 16B · 2CH`) and the signal path.

![Browsing a source](../assets/screenshot-browse.png)

First play, recorded end to end (demo data):

<video controls muted playsinline width="100%">
  <source src="../assets/video-first-play.mp4" type="video/mp4">
  <source src="../assets/video-first-play.webm" type="video/webm">
</video>

## Docker (recommended for a server / NAS)

Official multi-arch image (amd64 + arm64) on GHCR:

```bash
docker run -d --name auris -p 3000:3000 \
  -v auris-data:/data -v /path/to/my/music:/music:ro \
  --device /dev/snd \
  ghcr.io/mjcc30/auris:latest
# then open http://<host>:3000
```

Or with the example at the repo root:

```bash
git clone https://github.com/mjcc30/auris.git && cd auris
mkdir -p data music   # music = your library
$EDITOR docker-compose.yml   # adjust the ./music path
 docker compose up -d
```

- `data`: persistence (indexed library, playlists, settings, shares).
- `music`: music library mounted read-only — declare it as a "local" source in
  the UI (path `/music` inside the container).
- `/dev/snd`: access to the host DAC for bit-perfect playback (ALSA). Without
  this device, drop the option: Auris then drives other outputs (DLNA,
  browser, multiroom).

### CasaOS

Ready-to-use custom app: `packaging/casaos/docker-compose.yml`.
CasaOS → Apps → Custom App → paste the compose (the `x-casaos` labels fill in
title, description, icon and port_map automatically), then open
`http://<casaos-ip>:3000`. See `packaging/casaos/README.md`.

### Umbrel

Umbrel App Store app ready to submit: `packaging/umbrel/`
(`umbrel-app.yml` + `docker-compose.yml` + `icon.svg`, see
`packaging/umbrel/README.md`). Until the store validates it, local test:

```bash
APP_PORT=3000 APP_DATA_DIR=$PWD/.umbrel-test   docker compose -f packaging/umbrel/docker-compose.yml up
# then open http://localhost:3000
```

### Yunohost

Yunohost package (schema v2) in `packaging/yunohost/`: the release binary is
deployed to `/opt/auris`, served by systemd on `127.0.0.1` and exposed by the
Yunohost nginx (WebSocket included for the UI real-time).

```bash
sudo yunohost app install https://github.com/mjcc30/auris.git \
  --args "domain=example.tld&path=/auris&is_public=false&admin=$USER"

# then open https://example.tld/auris
```

See `packaging/yunohost/README.md` (sha256 to update at each release).

## Raspberry Pi (turnkey)

```bash
curl -fsSL https://raw.githubusercontent.com/mjcc30/auris/main/install.sh | sudo bash
# then: http://raspberrypi.local:3000
```

The script installs the latest stable release (the nightly with `--nightly`, or while no
stable release exists) into `/usr/local/bin/auris`: the `aarch64` binary on a 64-bit
system, the `armv7` one on a 32-bit system. It installs the missing packages (ALSA and
ffmpeg, plus python3 on a 32-bit system only), and creates the `auris` user, the data-dir `/var/lib/auris` and the
systemd unit `auris.service` (auto-start at boot). To remove it, see
[Uninstall](#uninstall).

## .deb package (Debian / Ubuntu / Raspberry Pi OS)

Comes with v0.9.1.

```bash
V=v0.9.2
curl -fsSLO "https://github.com/mjcc30/auris/releases/download/$V/auris_${V#v}-1_amd64.deb"   # or _arm64.deb
sudo apt install ./auris_*-1_amd64.deb
# the auris.service unit is enabled and started automatically
```

Verify integrity with the `.sha256` file published next to the package.
Removal: `sudo apt remove auris` stops Auris and keeps your data; `sudo apt purge auris`
also deletes `/var/lib/auris` and the `auris` user, unless that account was there before
Auris (its home is another folder).

## .rpm package (Fedora / RHEL / openSUSE)

Comes with v0.9.1.

```bash
V=v0.9.2
curl -fsSLO "https://github.com/mjcc30/auris/releases/download/$V/auris-${V#v}-1.x86_64.rpm"  # or .aarch64.rpm
sudo dnf install ./auris-*-1.x86_64.rpm
```

Removal: `sudo dnf remove auris` stops Auris and keeps your data and the `auris` user.
To delete the data too: `sudo rm -rf /var/lib/auris`. **The 0.9.1 package deletes
`/var/lib/auris` when you remove it**: install the newer package over it, or copy the folder first.

## Windows installer (.exe, Inno Setup)

1. Download **[auris-setup-x64.exe](https://github.com/mjcc30/auris/releases/download/nightly/auris-setup-x64.exe)**.
   If your browser holds the download back, choose to keep the file.
2. Double-click it. If a blue window says "Windows protected your PC", click
   **More info**, then **Run anyway** (the installer is not signed). Answer **Yes**
   when Windows asks to allow changes.
3. Choose your language and click **OK**.
   Click **Next** until **Install**, then **Finish**: Auris opens in your browser.
   If Windows asks about the network, click **Allow**.

Auris runs without a window: closing the page does not stop Auris. To open the page
again, choose **Auris** in the Start menu; to stop Auris, choose **Stop Auris**. To
update, download and run the installer again: it stops Auris by itself. The update
button of the page cannot do it, and tells you the same.

Auris also starts with Windows, without opening the page, unless you untick that box
during the installation. On a PC with several accounts, it starts for each person who
signs in, with their own music and settings. While one account is still signed in with
Auris running, the others open that same Auris.

Optional check: compare the SHA-256 of the file with
[checksums-installer-win.txt](https://github.com/mjcc30/auris/releases/download/nightly/checksums-installer-win.txt).
This download is the current development build; from v0.9.1, the installer is also on the
[latest stable release](https://github.com/mjcc30/auris/releases/latest).

## Flatpak (Linux x86_64)

Comes with v0.9.1.

```bash
# bundle from the release:
curl -fsSLO https://github.com/mjcc30/auris/releases/download/v0.9.2/auris.flatpak
flatpak install --user auris.flatpak
flatpak run audio.auris.Auris serve --port 3000
```

## Nix (Linux x86_64/aarch64, macOS arm64)

```bash
nix run 'github:mjcc30/auris/nix-nightly?dir=packaging/nix#auris' -- serve --port 3000
# or: nix profile install 'github:mjcc30/auris/nix-nightly?dir=packaging/nix#auris'
```

The flake packages the release binary for your platform
(`packaging/nix/flake.nix`, validated in CI by `nix build`). It follows the
`nightly` channel for now, whose binary changes on every build: the
nightly job re-pins its hashes on the rolling `nix-nightly` branch, so install
from that branch rather than `main`.

## Ready-to-flash disk image

From the [releases](https://github.com/mjcc30/auris/releases), download:

- `auris-pc-vX.Y.Z.img.xz` — x86_64 PC (embedded Debian stable, BIOS/UEFI bootable)
- `auris-rpi-vX.Y.Z.img.xz` — Raspberry Pi 4/5 (Raspberry Pi OS Lite arm64, ssh enabled on first boot)

The images are built on request, not with each release: a version may have none. The
[`nightly` prerelease](https://github.com/mjcc30/auris/releases/tag/nightly) holds
`auris-pc-nightly.img.xz` and `auris-rpi-nightly.img.xz`, which can be older than the
binaries next to them. The `.img.sha256` file is the checksum of the unpacked `.img`.

```bash
xz -dkc auris-rpi-vX.Y.Z.img.xz | sudo dd of=/dev/sdX bs=4M status=progress conv=fsync
# or flash the .img directly with Raspberry Pi Imager
```

## Standalone binaries (Linux / macOS / Windows)

For advanced users; on Windows, the [installer](#windows-installer-exe-inno-setup) is
the simple way. Download your platform's asset from the
[latest stable release](https://github.com/mjcc30/auris/releases/latest) or from the
[`nightly` prerelease](https://github.com/mjcc30/auris/releases/tag/nightly):

- `auris-x86_64-unknown-linux-gnu.tar.gz`
- `auris-aarch64-unknown-linux-gnu.tar.gz` (Raspberry Pi 4/5 64-bit)
- `auris-armv7-unknown-linux-gnueabihf.tar.gz` (32-bit ARM)
- `auris-aarch64-apple-darwin.tar.gz` (Apple Silicon; no Intel build)
- `auris-x86_64-pc-windows-msvc.tar.gz` (stable releases, from v0.9.1, also ship a `.zip`)

Verify integrity with the per-target checksum file published next to the asset, e.g. `checksums-x86_64-unknown-linux-gnu.txt` (`sha256sum -c`).

```bash
tar -xzf auris-x86_64-unknown-linux-gnu.tar.gz
./auris serve --port 3000
```

## From source

```bash
git clone https://github.com/mjcc30/auris.git && cd auris
cargo build --release
./target/release/auris serve
```

### Native build dependencies on Linux (e.g. WSL / Ubuntu / Debian)

Building from source needs the OpenSSL and ALSA system headers
(`openssl-sys` and `alsa-sys` crates via `cpal`):

```bash
sudo apt update && sudo apt install -y build-essential pkg-config libssl-dev libasound2-dev
```

Under WSL, use a separate target directory so Windows and Linux artifacts are
not mixed in `target/`:

```bash
cd /mnt/c/Users/mjcc/Documents/GitHub/volumio-bin
CARGO_TARGET_DIR=/tmp/auris-wsl-target cargo run -- serve --port 3000
```

Alternative without a Linux build: run the Windows binary through WSL interop
(no ALSA dependency needed on the Windows side):

```bash
cd /mnt/c/Users/mjcc/Documents/GitHub/volumio-bin/target/debug
./auris.exe serve --port 3000 --data-dir /tmp/auris-wsl
# then open http://localhost:3000 in the Windows browser
```

## Configuration

File `<data_dir>/config.toml` (created on first launch):

```toml
port = 3000
host = "0.0.0.0"
audio_device = "My USB DAC"   # optional, default = default device
volume = 80
auto_update = true

[[sources]]
name = "NAS"
kind = "smb"
host = "192.168.1.10"
share = "music"
user = "..."
password = "..."   # file with 600 permissions, never commit it
```

Environment variables: `AURIS_PORT`, `AURIS_HOST`, `AURIS_DATA_DIR`,
`AURIS_DEVICE`, `AURIS_VOLUME`, `AURIS_AUTO_UPDATE`.

### CamillaDSP (external DSP — convolution, FIR, room correction)

Auris can drive a local CamillaDSP instance (#82): it sends the stream through
a virtual loopback, CamillaDSP applies your config (FIR, EQ, convolution) then
plays to the DAC. If the instance is unreachable, Auris automatically falls
back to the internal DSP.

1. **Install CamillaDSP** from <https://github.com/HEnquist/camilladsp/releases>:
   - **Windows**: take **`camilladsp-windows-amd64.zip`** (**WASAPI** driver,
     the standard case). The `camilladsp-windows-asio-amd64.zip` variant is
     only for when you have an **ASIO** driver installed and want to use it —
     otherwise no device will be found.
   - **Linux**: `.deb` package or AppImage from the release. **macOS**: `.dmg`.
2. Unzip, then run `camilladsp <your-config>.yml` (the RPC websocket server
   listens on `ws://127.0.0.1:1234` by default; the sample configs enable it).
3. In Auris: **Settings → Playback → DSP → CamillaDSP** (or the `[camilla]`
   section of `config.toml` if the URL differs):

```toml
[camilla]
enabled = true
ws_url = "ws://127.0.0.1:1234"   # CamillaDSP RPC websocket
capture_device = "camilladsp"    # virtual loopback created by CamillaDSP
```

## CLI commands

The full reference — with real captured output (`--help`, startup log,
`version`, `audio-devices`) — is on the [CLI reference](cli.md) page:

```bash
auris serve --port 3000   # web UI + player (default command)
auris version             # version + build info
auris audio-devices       # list detected DACs
auris update              # check + apply an update — see [Updates](howto-updates.md)
```
