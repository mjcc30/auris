# Auris — the ear first

**Cross-platform audiophile player in a single Rust binary.**

*Self-hosted music server & bit-perfect music player — open-source alternative to
Volumio, moOde, Navidrome, Roon (NAS SMB/DLNA, DSD256 USB DAC, Subsonic API + MPD,
PWA, Docker).*

Plug a Raspberry Pi + a USB DAC, point it at your NAS, open
`http://<ip>:3000` from your phone: your music plays **bit-perfect** — the file
reaches your DAC exactly as stored, unaltered — up to **DSD256**.

![palette](../assets/logo.png)

![Auris web interface — home](../assets/screenshot-home.png)

> Want to leave Volumio, moOde, Navidrome or Roon? See the
> ["alternatives to Volumio" comparison](alternatives.md).

## Quick start — 3 steps

1. **Add a source**: Settings → Sources → your NAS (SMB), a local folder,
   or a streaming service.
2. **Scan**: press “Scan this source” — the library fills itself in the background.
3. **Play**: open Browse, pick a track, press play — from any screen on the network.

## Why Auris?

- **One single binary**, turnkey: Raspberry Pi, Linux, macOS, Windows.
- **Your NAS** (SMB/CIFS, UPnP/DLNA) or your local files, no cloud.
- **Bit-perfect**: no resampling, DSD64–256 via DoP straight to the DAC.
- **Spotify-style web UI**, embedded in the binary, controllable from any
  screen on the network.
- **Update notice** from GitHub releases: Auris never installs an update by itself.
- **AGPL v3**: the code stays free, community plugins included.

## One-line install

```bash
curl -fsSL https://raw.githubusercontent.com/mjcc30/auris/main/install.sh | sudo bash
```

Then open **http://<machine-ip>:3000**.

It installs the latest stable release. To follow the nightly, use this command
instead, also each time you run it again:

```bash
curl -fsSL https://raw.githubusercontent.com/mjcc30/auris/main/install.sh | sudo bash -s -- --nightly
```

For your account only, without root, see
[Install](install.md#install-script-linux).

## Links

- [Source code](https://github.com/mjcc30/auris) · [Releases](https://github.com/mjcc30/auris/releases)
- [Kanban](https://github.com/users/mjcc30/projects/2) · [Roadmap](ROADMAP.md)
- [Feature guides](GUIDES.md) · [Updates & channels](howto-updates.md) · [CLI reference](cli.md) · [Beta testers](BETA.md) · [Report a bug](BUG_REPORTING.md)
- [Manifesto](https://github.com/mjcc30/auris/blob/main/MANIFESTO.md) · [Contributing](https://github.com/mjcc30/auris/blob/main/CONTRIBUTING.md)
