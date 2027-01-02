# Auris

A cross-platform audiophile music player in a **single Rust binary** — the Volumio spirit, natively.

> Français : voir [docs/fr/README.md](docs/fr/README.md). English is the primary language of this repo (code, commits, PRs, issues, docs); the French documentation is kept under `docs/fr/`.

> **Keywords**: *self-hosted music server*, *bit-perfect music player*,
> **alternative to Volumio / moOde / Navidrome / Roon**, NAS (SMB/CIFS, DLNA/UPnP),
> USB DAC up to DSD256 (DoP), Subsonic + MPD API, web/PWA interface, Docker,
> Raspberry Pi, no cloud, AGPL v3. See the
> [comparison of Volumio alternatives](docs/en/alternatives.md).

- Music hosted on a **NAS** (SMB/CIFS, UPnP/DLNA, HTTP) or locally
- **Bit-perfect** output to a USB DAC, from PCM up to **DSD256** (via DoP)
- Controllable from any browser (phone, tablet, PC) with a **Spotify-like** interface
- **Update notice** from GitHub releases: Auris never installs an update by itself
- Turnkey: **Raspberry Pi**, Linux, macOS, Windows — a single file to run

![Auris web interface — home](docs/assets/screenshot-home.png)

[![CI](https://github.com/mjcc30/auris/actions/workflows/ci.yml/badge.svg)](https://github.com/mjcc30/auris/actions/workflows/ci.yml)
[![License: AGPL v3](https://img.shields.io/badge/License-AGPL%20v3-blue.svg)](https://www.gnu.org/licenses/agpl-3.0.html)
[![Release](https://img.shields.io/github/v/release/mjcc30/auris)](https://github.com/mjcc30/auris/releases)

> **AGPL v3** license: the code is free, and any modified version that is distributed must
> make its source code available. See [MANIFESTO.md](MANIFESTO.md).

## Quick start

### Windows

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
update, download and run the installer again.

Optional check: compare the SHA-256 of the file with
[checksums-installer-win.txt](https://github.com/mjcc30/auris/releases/download/nightly/checksums-installer-win.txt).
This download is the current development build; from v0.9.1, the installer is also on the
[latest stable release](https://github.com/mjcc30/auris/releases/latest).

### Raspberry Pi / Linux

```bash
# Raspberry Pi / Linux — one-line install, for the whole machine:
curl -fsSL https://raw.githubusercontent.com/mjcc30/auris/main/install.sh | sudo bash

# then open from any device on the network:
http://<machine-ip>:3000
```

It installs the latest stable release. To follow the nightly, use this command
instead, also each time you run it again:

```bash
curl -fsSL https://raw.githubusercontent.com/mjcc30/auris/main/install.sh | sudo bash -s -- --nightly
```

For your account only, without root:
[install guide](docs/en/install.md#install-script-linux).

Or with Docker (image published on GHCR):

```bash
docker run -d --name auris -p 3000:3000 \
  -v auris-data:/data -v /path/to/music:/music:ro \
  ghcr.io/mjcc30/auris:latest
```

Other methods: `.deb` / `.rpm` package, flatpak bundle, `nix run …#auris`, or a
ready-to-flash disk image (PC x86_64 / Raspberry Pi), see
[docs/en/install.md](docs/en/install.md). The `.deb`, `.rpm` and flatpak packages come
with v0.9.1. The Homebrew and winget packages are not published yet.

From source:

```bash
git clone https://github.com/mjcc30/auris.git && cd auris
cargo run -- serve --port 3000
```

### Which version is running? How do I update?

Every build embeds a **stamp** (git commit + build date), shown at the bottom
of the UI sidebar (`v0.9.1 · 7f978fb`) — so it shows up in your
screenshots, and on hover (title) with the exact date. Three ways to read it:

```bash
auris version                          # e.g.: auris 0.9.1 (7f978fb, build 2026-12-23 13:05 UTC)
curl -s http://127.0.0.1:3000/api/system/info   # JSON: version, git, build_time, os, arch…
# or simply: hover over the bottom of the sidebar in the UI
```

Update:

```bash
auris update        # downloads and replaces the binary from GitHub releases (then restart)
```

From source: `git pull`, rebuild the UI (`cd ui && npm run build`) then
`cargo build --release -p auris`, and **kill the old instance** before relaunching
(otherwise it is the old one still answering on port 3000):

```bash
# Windows
netstat -ano | findstr :3000     # find the PID
taskkill /F /PID <pid>
# Linux/macOS
lsof -ti :3000 | xargs -r kill
./target/release/auris serve --port 3000
```

## Auris vs Volumio, moOde, Navidrome, Roon

| Criterion | **Auris** | Volumio | moOde | Navidrome | Roon |
|---|---|---|---|---|---|
| License / price | **AGPL v3, free** | MIT, freemium | GPL v3, free | GPL v3, free | ~€15/month |
| Form | **Single Rust binary** (~15 MB) | ~1 GB OS image | ~1 GB OS image | Binary/Docker | Server + subscription |
| NAS (SMB, UPnP, HTTP) | ✅ | ✅ | ✅ | ✅ | ⚠️ |
| Bit-perfect DAC | ✅ PCM DXD, **DSD256 (DoP)** | ✅ | ✅ | ⚠️ | ✅ |
| Mobile web interface | ✅ Spotify-like | ✅ | ✅ | ✅ | ✅ |
| Native mobile apps | ✅ via **OpenSubsonic API** | ⚠️ paid | ⚠️ | ✅ | ✅ |
| Automatic update | ⚠️ checks, you install | ⚠️ | ⚠️ | ✅ | ✅ |
| Web radio recording | ✅ (auto split) | ❌ | ❌ | ❌ | ❌ |

Detailed comparison and FAQ ("alternative to Volumio", "self-hosted music server"):
[**docs/en/alternatives.md**](docs/en/alternatives.md) (also published on the GitHub Pages site).

## Platforms

| Platform | Target | Status |
|---|---|---|
| Raspberry Pi 4/5 (64-bit) | `aarch64-unknown-linux-gnu` | ✅ CI |
| Linux x86_64 | `x86_64-unknown-linux-gnu` | ✅ CI |
| macOS Apple Silicon | `aarch64-apple-darwin` | ✅ CI |
| Windows x86_64 | `x86_64-pc-windows-msvc` | ✅ CI |

## Architecture

```
crates/
├── auris/          final binary (CLI: serve, update, audio-devices, version)
├── auris-core/     models + errors
├── auris-sources/  local, SMB (NAS), HTTP, UPnP/DLNA
├── auris-player/   PCM decoding (symphonia) + DSD (DSF/DFF → DoP), cpal output
├── auris-store/    storage port: SQLite adapter (in use), sled (older libraries)
├── auris-library/  library index, scan, search, covers
├── auris-web/      REST API + WebSocket + embedded UI (rust-embed)
└── auris-updater/  self-update from GitHub releases
ui/                 web interface (Vite + TypeScript), built then embedded into the binary
docs/               specifications, brand guidelines, API, plugin system, showcase site
```

A single binary = zero external dependencies to install (apart from the system audio library:
`libasound2` on Linux, present by default on Raspberry Pi OS).

## Documentation

- [Technical specifications](docs/en/SPECIFICATIONS.md)
- [Alternatives to Volumio, moOde, Navidrome, Roon — comparison](docs/en/alternatives.md)
- [Features (MoSCoW)](docs/en/FEATURES.md) and [user stories](docs/en/USER_STORIES.md)
- [Brand guidelines](docs/en/CHARTE_GRAPHIQUE.md)
- [REST API v1 + WebSocket](docs/en/API.md)
- [Build from source — cargo, nix, docker](docs/en/BUILD.md)
- [Community plugin system](docs/en/PLUGIN_SYSTEM.md)
- [Roadmap & milestones](docs/en/ROADMAP.md)
- [Kanban (project board)](docs/en/BOARD.md)
- [Manifesto](MANIFESTO.md)

## Contributing

See [CONTRIBUTING.md](CONTRIBUTING.md): conventional commits (checked in CI by
cocogitto), TDD (tests required with the code), minimum coverage, PR reviews.
The kanban board and labels are described in [docs/en/BOARD.md](docs/en/BOARD.md).

Code of conduct: [CODE_OF_CONDUCT.md](CODE_OF_CONDUCT.md).
Report a bug: [guided issue](https://github.com/mjcc30/auris/issues/new?template=bug_report.yml) (or the "Report a bug" button in Settings) — see [docs/en/BUG_REPORTING.md](docs/en/BUG_REPORTING.md).
Report a vulnerability: [SECURITY.md](SECURITY.md) (private disclosure, no public issue).

## License

[AGPL v3](LICENSE) — © 2026 Auris contributors.
