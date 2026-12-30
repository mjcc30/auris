# Alternatives to Volumio, moOde, Navidrome, Roon: the comparison (2026)

Looking for a **Volumio alternative**, a free open-source **self-hosted music
server**, or an audiophile player for your NAS + USB DAC?
This page compares **Auris** with Volumio, moOde, Navidrome and Roon, without beating around the bush.

> TL;DR — **Auris** targets the same use as Volumio (Raspberry Pi + DAC + web
> interface from the phone) but as a **single native Rust binary**, 100 % open source (AGPL v3),
> with **bit-perfect output up to DSD256** and **updates you install when you choose**.

## Comparison table

| Criterion | **Auris** | Volumio | moOde | Navidrome | Roon |
|---|---|---|---|---|---|
| License | AGPL v3 (free) | MIT (freemium "MyVolumio") | GPL v3 | GPL v3 | Proprietary |
| Price | **Free** | Free, but paid cloud features | **Free** | **Free** | ~€15/month |
| Form | **Single binary** (Rust) | Full OS image (Debian) | Full OS image | Binary + Docker | Subscription + "Roon Core" server |
| Size / footprint | ~15 MB, low consumption | ~1 GB image, medium consumption | ~1 GB image | ~30 MB | ~200 MB+ |
| NAS: SMB/CIFS, UPnP/DLNA, HTTP | ✅ native | ✅ | ✅ | ✅ (via Subsonic) | ⚠️ via others |
| Bit-perfect USB DAC output | ✅ PCM up to DXD, **DSD256 via DoP** | ✅ (DSD via DoP depending on version) | ✅ native DSD | ⚠️ via Subsonic clients | ✅ (Roon Ready / RAAT) |
| Modern web interface (Spotify-like) | ✅ embedded, mobile responsive | ✅ | ✅ (MPD web) | ✅ | ✅ (official app) |
| **Native mobile clients** | ✅ via **OpenSubsonic API** (tried: Symfonium, Tempus, Chora, Outro) | ⚠️ paid MyVolumio app / plugins | ⚠️ generic MPD clients | ✅ **native OpenSubsonic** | ✅ official app included |
| Automatic update | ⚠️ checks, you install | ⚠️ manual / cloud | ⚠️ manual | ✅ Watchtower | ✅ |
| Multi-room (multiroom) | ✅ native | ✅ (partly paid) | ❌ | ⚠️ via clients | ✅ zones |
| Web radio recording | ✅ (auto split by track) | ❌ | ❌ | ❌ | ❌ |
| Lyrics (LRCLIB) + MusicBrainz metadata | ✅ | ⚠️ plugins | ❌ | ⚠️ via plugins | ✅ (paid) |
| "Artist" web radio (Instant Mix-like) | ✅ | ⚠️ plugins | ❌ | ✅ (smart playlists) | ✅ (Roon Radio, paid) |
| Installable / offline PWA | ✅ | ❌ | ❌ | ❌ | ✅ app |
| Docker / CasaOS / Yunohost | ✅ (official image) | ⚠️ official image | ❌ | ✅ | ❌ |
| GPIO buttons + IR remote (Raspberry Pi) | ✅ native (`[settings.hardware]`) | ⚠️ paid/premium plugin | ❌ | ❌ | ❌ |
| MPD server | ✅ native (port 6600, tried with M.A.L.P.) | ✅ internal MPD | ✅ internal MPD | ❌ | ❌ |
| Self-hosted, no mandatory cloud | ✅ | ⚠️ MyVolumio account pushed | ✅ | ✅ | ❌ (Roon account required) |

## When to choose what?

- **Volumio**: very polished interface and plugin ecosystem, but a heavy OS image,
  increasingly paid cloud features and partly proprietary cloud-side code.
  → Auris is its **lightweight open-source alternative**, same use (Pi + DAC + browser).
- **moOde**: excellent free audiophile player for Raspberry Pi, very complete on the
  audio rendering side (MPD). → Less of a "server": no modern API for mobile apps, no native multi-room.
- **Navidrome**: the reference **self-hosted music server** with Subsonic clients.
  → Auris happens to expose an **OpenSubsonic-compatible API**: the same mobile apps
  (tried: Symfonium, Tempus, Chora, Outro; others should work, not tried) connect directly to Auris.
- **Roon**: the most polished experience on the market (metadata, Roon Radio, multi-room),
  but **paid and proprietary**, with a mandatory cloud account.
  → Auris takes its strong ideas for free: enriched artist page (MusicBrainz,
  Wikipedia bio, similar artists), "signal path", K7-style radio recording.

## Auris in 30 seconds

```bash
# Raspberry Pi / Linux, one-line install, for the whole machine:
curl -fsSL https://raw.githubusercontent.com/mjcc30/auris/main/install.sh | sudo bash
# then open from any device on the network:
http://<machine-ip>:3000
```

It installs the latest stable release. To follow the nightly, use this command
instead, also each time you run it again:

```bash
curl -fsSL https://raw.githubusercontent.com/mjcc30/auris/main/install.sh | sudo bash -s -- --nightly
```

For your account only, without root, see
[Install](install.md#install-script-linux).

- A single Rust binary, zero dependencies to install (apart from `libasound2`, already present on Raspberry Pi OS).
- Point it at your **NAS** (SMB/CIFS, UPnP/DLNA) or a local folder: the library scans itself.
- **Bit-perfect**: no resampling; DSD64–DSD256 in DoP to your USB DAC.
- Embedded **Spotify-like** web interface, controllable from phone, tablet or PC.
- **Update notice** from GitHub releases: Auris never installs an update by itself.
- **OpenSubsonic** API (`/rest/…`) to plug in the existing mobile apps.

## Frequently asked questions (FAQ)

**Is Auris a free alternative to Volumio?**
Yes: 100 % free and open source (AGPL v3), no cloud account or paid tier,
slightly leaner than a full OS image.

**Can I use my Subsonic apps (Symfonium, Tempus…) with Auris?**
Yes (tried: Symfonium, Tempus, Chora, Outro; other apps should work, not tried): Auris implements the OpenSubsonic API (`/rest/ping`, `getArtists`, `getAlbumList2`,
`search3`, `stream`, `getCoverArt`, `star`, `scrobble`…). Enter the server URL and,
if configured, the access token in the settings.

**Is the USB DAC read bit-perfect, including DSD?**
Yes: PCM up to DXD and DSD64–DSD256 via DoP, without conversion (see
[Signal Path](SPECIFICATIONS.md)).

**Does it run on Raspberry Pi?**
Yes, official `aarch64` image and binary, one-line install.sh.

---
*See also: [features](FEATURES.md), [parity with Volumio 4](SPEC_VOLUMIO.md),
[installation](install.md), [manifesto](https://github.com/mjcc30/auris/blob/main/MANIFESTO.md).*
