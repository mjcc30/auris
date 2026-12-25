# Parity specification — Volumio 4 vs Auris

Analysis of the features, specs and docs of **Volumio 4** (latest version: **4.245**, published on **November 6, 2026**) and comparison with Auris. Volumio 4 is a "complete engine overhaul": **Debian Bookworm** base, recent Linux kernel, **up-to-date MPD**, platforms **Raspberry Pi + PC x86/x64**, clean install from Volumio 3 (Pi 1/Zero dropped). The "**Nova**" interface is redesigned (large covers).

> Auris constraint (AGPL-3.0-only): no DRM or licensed API. Volumio's "Premium" functions are replaced by **open equivalents** (open protocols, community integrations with a user account, or 100 % local embedded code).

## Comparison table

| Domain | Volumio 4.245 | Auris | Status / ticket |
|---|---|---|---|
| **System** | Debian Bookworm, recent kernel, OTA, logs | Single cross-platform Rust binary, **built-in updates done** | Done (#7) |
| **Playback** | Bit-perfect, gapless, recent MPD (large libraries) | Gapless + bit-perfect playback done | Done |
| **DSD** | DoP up to DSD256, **Direct DSD up to DSD512** on compatible DACs | DSD64–256 via DoP done, native DSD (ASIO/ALSA DSD) planned v1.1 | Partial (#6 in progress) |
| **Resampling / DSP** | Resampling (soxr), EQ, crossfade, room correction via plugins (FusionDsp) | **10-band EQ done**; soxr resampling planned v0.5; crossfade/loudness/IR not done | Backlog #37 |
| **Audio outputs** | USB DAC (extended list), HDMI/I2S, **Bluetooth** output (Wireless Output Manager, experimental), "play here" | DAC selection **multi-host cpal done** (commit `1221c75`), browser "Play here" done, HDMI/I2S via ALSA, **BT done (#34)**: BlueZ management (scan/pair/connect/trust) via `bluetoothctl` on Linux, `is_bluetooth` + A2DP output selection on all OS, Settings > Bluetooth + player-bar marker | BT audio needs a connected A2DP device to validate end-to-end |
| **Receivers / Connect** | AirPlay, Chromecast, **Spotify Connect**, TIDAL/Qobuz Connect, **Roon Ready** | Planned v0.6 (open / free protocols) | #24, #25, #28 |
| **DLNA renderer** | Can send playback to a third-party DLNA device | UPnP source done (#11), renderer not done | Backlog #35 |
| **Network** | Ethernet + Wi-Fi **simultaneous**, hotspot, proxy | Implicit network | Backlog #44 |
| **NAS** | SMB/NFS/UPnP, auto scan, covers | **SMB/UPnP sources done, scan + covers done** | Done |
| **Web radios** | Radio player (endless streams, favorites, ICY metadata) | Not done | Backlog #36 |
| **Multiroom** | Synchronized grouping up to **6 rooms** | Planned v0.6 (SnapCast-style, open protocol) | #23 |
| **CD** | CD rip + "low-noise" playback from USB burner | Rip via whipper planned | #27 |
| **Nova UI** | Large covers, genre/decade grid, global search, artist pages (bio, similar, top tracks), **searchable** settings | Library + Browse covers done (`1221c75`), global search done, artist page done, Nova-style settings planned v0.5 | Facets/enrichment: #41 ; bio/similar data: #26 |
| **Search** | Global search + multi-source "super search" (Premium, AI-assisted) | Library search done; embedded multi-source semantic search not done | Backlog #38 |
| **Lyrics** | Lyrics (Premium) | Not done — LRCLib (open API) | Backlog #39 |
| **Backup** | Cloud config backup (Premium) | Not done — local ZIP + WebDAV (open) | Backlog #40 |
| **Plugins** | Community repo `volumio-plugins-sources-bookworm`, GPIO buttons plugin, etc. | **Community plugin system v0.4** (JSON-RPC stdio, registry) | #8 |
| **API** | socket.io **v1.7.4** + REST (BLE mobile app) | Native REST v1 + JSON WebSocket | socket.io compat: #45 |
| **Screen** | Touch HDMI, "from afar" display mode (cover + clock) | Web UI only | Backlog #42 |
| **GPIO / IR** | GPIO buttons (plugin), IR remote | **Done**: GPIO buttons (gpiochip) + lircd IR — [hardware.md](hardware.md) | #43 ✅ |
| **Installation** | Ready-to-flash RPi + PC x86/x64 disk images | install.sh + packages planned v1.0 | #12, images: #46 |
| **Mobile** | iOS/Android app (BLE + socket.io) | Responsive web UI ; remote via the native API | Native app: beyond v1.0 |

## Volumio Premium features → open Auris equivalents (v0.6)

| Volumio Premium | Auris equivalent (AGPL constraint) | Ticket |
|---|---|---|
| Native TIDAL / Qobuz | Community public APIs, personal account required | #25 |
| Spotify Connect | librespot (MIT) | #24 |
| Multiroom up to 6 | Open synchronized multiroom (SnapCast-style) | #23 |
| CD rip + playback | whipper / AccurateRip (Linux) | #27 |
| Cloud backup | Local ZIP + WebDAV | #40 |
| "AI" search | 100 % embedded semantics (local embeddings, no third-party API) | #38 |
| Lyrics | LRCLib (open) | #39 |
| Connect (TIDAL/Qobuz/Spotify) | #24 + #25 | #24, #25 |
| AirPlay / Chromecast / Roon Ready | Open protocols (shairport, CastV2, RAAT) | #28 |

## Volumio 4 bugs noticed on the user side (fixed in Auris)

Tickets **#29–#33** (fixed in commit `1221c75`, closed):

- **#29** — the DAC plugged into the PC did not appear: `/api/audio/devices` no longer enumerates only one cpal host → **all hosts** + "refresh" button + WSL/Windows hint.
- **#30** — NAS playback impossible even "Play here": the engine required a cpal device → **"browser only" fallback** (real-time drain thread → `/ws/audio`).
- **#31** — no thumbnails in Browse → **`GET /api/browse/cover?uri=`** (cover.jpg/folder.jpg/… or embedded cover).
- **#32** — global search had no effect → **dedicated results view** (Artists + Albums + Tracks).
- **#33** — clicking an artist did nothing → **`GET /api/library/artists/{id}`** returns albums + tracks + cover, dedicated artist page.

## Remaining Volumio 4 gaps → new tickets

- **#34** — Bluetooth audio output (Wireless Output Manager equivalent): done — BlueZ management + A2DP output selection (Linux `bluez_output.*`, Windows WASAPI), Settings > Bluetooth
- **#35** — DLNA/UPnP renderer (stream to a third-party device)
- **#36** — Web radios (endless streams, favorites, ICY)
- **#37** — Advanced local DSP: crossfade, loudness, room correction (FusionDsp-type)
- **#38** — Multi-source super search + embedded semantics
- **#39** — Synced lyrics (LRCLib)
- **#40** — Config backup/restore (ZIP + WebDAV)
- **#41** — Nova-style UI: Genres/Decades facets, large covers, enriched artist page
- **#42** — HDMI "from afar" display mode (cover + clock)
- **#43** — ✅ GPIO buttons + IR remote (RPi)
- **#44** — Simultaneous Ethernet + Wi-Fi
- **#45** — Volumio socket.io API compatibility (existing clients)
- **#46** — Ready-made installation images (RPi/PC x86, .deb/.rpm)

All added to the [kanban](https://github.com/users/mjcc30/projects/2) in Backlog (milestone v0.6.0 #7 or v1.0.0 #5).

## Nova parity (interface) — done/missing matrix (#158)

Sources analyzed on 2026-11-30: https://volumio.com/fr/nova/ and
https://volumio.com/fr/get-started/#premium (Volumio OS 4.258, 2026-11-20).

### Nova features (free, included with the device)

| Nova feature | Auris | Status / ticket |
|---|---|---|
| Large covers, Nova look | Library + Browse + Cover Flow covers (Classipod theme) | Done (#41, #118) |
| Synced lyrics (line by line) | LRCLIB, Lyrics tab of the Now Playing panel | Done (#39) |
| Single search grouped by type | Multi-source global search, results Artists/Albums/Tracks | Done (#71) |
| Search within Settings | Settings search | Done (#92) |
| Light / dark / system theme | 3 themes + custom accent | Done (#72) |
| **Pins at the top of Browse** (albums, playlists, stations, sources) | Pins on Home only (`Pinned` rail) | **Missing → #174** |
| Perf: 1st screen ~209 KB, translations + streaming lazy-loaded, next screens prefetched | Single bundle, embedded i18n, no prefetch | **Missing → #177** |
| **Customizable player: up to 3 actions of choice** (Share, Add to a playlist, Play in this browser) | Fixed actions in the player bar | **Missing → #175** |
| **Player keyboard shortcuts**: Space play/pause, ←/→ ±10 s, ↑/↓ volume, M mute | Escape only in Display mode (checked in `App.tsx` `onKey`) | **Missing → #176** |
| Quality badge under the title (bits, rate, format) | Format badge in the player bar + panel | Done |
| Lyrics + "About" view (album story, credits) | Info tab of the panel (metadata); credits/story not done | Partial (#26) |
| One-handed mobile search | Responsive UI + PWA | Done (#95) |
| "Describe what you want to hear" super search | Free embedded semantic search | Done (#38) |
| Settings reorganized by groups | Nova-style settings | Done (v0.5, #155) |
| **Accessibility**: text Small→Larger, button explanations (hover/focus/long-press), voice announcement of track changes, focus ring, targets ≥ 56 px | AAA contrasts + aria-label done; text size and 56 px targets not done | **Partial → #178** |
| Adaptive screens (1920×515 banner, HDMI, tablet, phone) | Responsive + HDMI "from afar" Display mode | Done (#42) |
| HDMI Display mode (cover, time, next) | Done | Done (#42) |

### Volumio Premium features → open Auris equivalents

| Volumio Premium (4.258) | Auris equivalent | Status / ticket |
|---|---|---|
| Native TIDAL / Qobuz + Connect | Community APIs, personal account | #25 |
| AI super search + AI playlists | 100 % local, free semantics | Done (#38) |
| Infinity playback "AI DJ" | Flow / Automix (skip learning, beat-matched) | Done (#120, #121) |
| Similar artists/albums + credits | Enriched metadata | #26 |
| Synchronized multiroom (6 rooms) | Open multiroom (SnapCast-style) | Done (#23, #94) |
| CD playback + extraction | whipper / AccurateRip | Done (#27) |
| Bluetooth playback, digital/analog inputs | line-in done (#75) ; BT output done (#34) ; optical/HDMI eARC inputs: backlog |
| Highresaudio.com | Personal-account streaming source | #25 |
| "Play here" (browser) | Free "Play here" | Done (#19) |
| Up to 6 devices + remote access | Multiroom + web UI/PWA | Done (#23, #95) |
| Synced playlists/favorites (MyVolumio) | Account-style cloud sync | #157 |

### Remaining prioritized gaps (tickets created on 2026-11-30)

1. **#176** — Player keyboard shortcuts (Space, ←/→ ±10 s, ↑/↓ volume, M mute) — quick win, high UX value.
2. **#174** — Pins at the top of Browse (complete #70: albums, playlists, radios, whole sources).
3. **#175** — Customizable player: choose up to 3 quick actions (Share / Add to a playlist / Play in this browser).
4. **#178** — Accessibility: adjustable text size, tactile targets ≥ 56 px, voice announcement on track change.
5. **#177** — Perf: 1st-screen weight budget (~209 KB), lazy-loaded translations and streaming, next-screen prefetch.

Still in backlog (not ticketed here): auto-detected NAS (share scanning),
one-tap DSP presets (FusionDSP), "Save queue as playlist",
release notes before update + post-auto-update notification, dynamic favicon
during playback, optical/HDMI eARC/Bluetooth inputs, plugin catalog +
auto-update (#154).

## Sources

- https://volumio.com/experience/ — "Volumio OS 4: the engine" (Debian Bookworm, recent MPD, RPi + PC x86/x64, v4.245 of 2026-11-06)
- https://help.volumio.com/en/articles/74-everything-you-need-to-know-about-updating-to-volumio-4 — official Volumio 4 announcement
- https://volumio.com/direct-dsd-support-volumio-dsd512/ — Direct DSD up to DSD512
- https://volumio.com/fr/nova/ — Nova page (features + 209 KB perf + shortcuts + accessibility), fetched 2026-11-30
- https://volumio.com/fr/get-started/ — Volumio OS 4.258 (2026-11-20) + Premium list, fetched 2026-11-30
- https://community.volumio.com/t/fusiondsp-the-complete-dsp-center-for-volumio3-and-volumio4/50474 — community DSP
- https://community.volumio.com — multiroom (up to 6 devices), changelog
- https://github.com/volumio/docs and https://github.com/volumio/volumio-plugins-sources-bookworm — developer docs + plugin repo
- https://volumio.com/get-started/ — platforms and installation images
