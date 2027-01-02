# Technical specifications — Auris

Reference document. Any change goes through an ADR (see `docs/adr/`).

## 1. Vision

A self-contained audiophile player, a single Rust binary, controllable from a browser,
that reads music from a NAS and delivers it bit-perfect to a DAC (PCM up to
32 bit/768 kHz, DSD up to DSD256).
It is made for the music lover who hosts the family's music and for the rest of
the household: it plays all of it, on the DAC or on any screen, and just works.
Who it is for and what must work: [product requirements](PRD.md).

## 2. Target platforms

| Platform | Rust target | Min version | CI build |
|---|---|---|---|
| Raspberry Pi 4/5 64-bit | `aarch64-unknown-linux-gnu` | Raspberry Pi OS 12 (Debian 12) | Debian 12 container + cross arm64 (libasound2-dev:arm64) |
| Linux x86_64 | `x86_64-unknown-linux-gnu` | Debian 12 / Ubuntu 22.04 | Debian 12 container |
| macOS | `aarch64-apple-darwin` | macOS 13 Ventura | macos-latest |
| Windows x86_64 | `x86_64-pc-windows-msvc` | Windows 10 1809+ | windows-latest |

Build constraint: **Rust first**. A crate that compiles C must be on the list of
[ADR-0002](adr/0002-pure-rust-no-c-deps.md) and build for every target: each one
needs a C compiler. TLS via `native-tls` (SChannel on Windows, SecureTransport on macOS,
system OpenSSL on Linux — provided by the OS, not compiled by us).

## 3. Software architecture

Cargo workspace monorepo, a single `auris` binary:

```
ui/ (Vite+TS) --build--> ui/dist/ --rust-embed--> auris-web --embed--> auris binary
crates/auris        CLI (clap) + wiring (config, startup, clean shutdown)
crates/auris-core   models, errors, events
crates/auris-sources  backends: local, SMB2/3, HTTP(S) range, UPnP/DLNA
crates/auris-player   decoding + playback engine + audio output (cpal)
crates/auris-store    storage port: SQLite adapter (in use), sled adapter (older libraries)
crates/auris-library  embedded index (through auris-store), scan, search
crates/auris-web      REST API v1 + WebSocket + embedded UI
crates/auris-updater  GitHub self-update
```

Threads: command engine (1 thread) + per-track decoding worker (1 thread)
+ position clock (1 thread) + cpal callbacks (real-time) + tokio runtime
for the web. Inter-thread communication: std channels + `ringbuf` for audio.

## 4. Audio pipeline (heart of the project)

```
file (local/SMB/HTTP/UPnP) -> SeekRead -> decoder -> ringbuf -> cpal callback -> DAC
                                     |                                    ^
                                     +-- PCM: symphonia -> f32 interleaved |
                                     +-- DSD: DSF/DFF -> DoP 24 bits -----+
```

- **PCM**: FLAC, WAV, AIFF, CAF, ALAC, MP3, AAC/M4A (ISOBMFF + ADTS), OGG Vorbis,
  WavPack (.wv, via `symphonia-codec-wavpack`, lossless or lossy) — all via
  symphonia first. f32 output, no resampling (the stream is created at the
  file's native rate).
- **ffmpeg fallback**: if symphonia does not know the format (Opus, WMA, APE, TTA,
  Musepack...) and an `ffmpeg` binary is available (env `AURIS_FFMPEG` or
  PATH; installed by `install.sh`), the file is piped from the source to
  `ffprobe` (metadata/duration/spec) then `ffmpeg -f f32le` (decoding). Seek by
  relaunching the process with `-ss` on the output (a pipe is not seekable). If the
  duration is missing (OGG via pipe), it is measured by a fast full decode.
- **DSD**: DSF and DFF parsed natively (no DoP-in-the-box); DSD64/128/256
  encapsulated in **DoP 24 bits** (markers 0x05/0xFA) and sent on a cpal
  I24 (or shifted I32) stream at `dsd_rate/16`. The DAC receives native DSD.
- **DoP limit (DSD256)**: the DoP carrier runs at `dsd_rate/16`: DSD256 → 705.6 kHz,
  inside the 768 kHz PCM ceiling of §1; DSD512 would need 1 411.2 kHz. DoP is
  documented and tested up to DSD256. The code sets no explicit cap: the DAC or
  the driver decides, and no DSD512 DoP test has been made.
  With `dsd_mode = native` (Linux, #756) the output unwraps the DoP frames
  bit-exact into `DSD_U32_BE` (or `_LE`) at `dsd_rate/32` and writes them to the
  ALSA `hw:` card directly, which goes up to DSD512 (DoP stops at DSD256). If the
  card exposes no DSD format, DoP is used, then PCM when DoP cannot open either.
- **Gapless**: tracks with the same spec chained without rebuilding the cpal stream.
- **Volume**: software in f32 (0–100 %), applied in the callback; bit-perfect
  option (hardware volume only) in v1.1.
- **Seek**: `SeekMode::Coarse` symphonia + decoder reset; chunks of the old
  generation are invalidated (generation counter in the ringbuf).

## 5. Music sources

| Source | Protocol | Notes |
|---|---|---|
| Local | fs | recursive walk, `src://<id>/...` paths |
| SMB/CIFS (NAS) | pure Rust SMB2/3 (`smb2`) | `read_at` range reads, dedicated worker thread |
| HTTP(S) | Range requests | webradios, m3u/m3u8 playlists |
| UPnP/DLNA | SSDP + SOAP ContentDirectory | automatic LAN discovery |

## 6. Library

- Embedded **SQLite** index, `<data_dir>/library.sqlite` (no external server).
  The library of an Auris up to 0.9.1, on sled, is converted at the first start: it
  needs free space of three times the size of `library/`, plus 64 MB. Without it, or
  on a disk where SQLite cannot be used, Auris goes on with sled, says so in the log
  and tries again at the next start.
- The old `library/` folder is kept for two releases. An older Auris installed again
  opens it: it does not see what was changed since the conversion.
- Incremental source scan, metadata probing (title, artist, album,
  track, disc, year, genre, duration, embedded cover).
- Album/artist aggregation, full-text search (title/artist/album/genre).
- Covers served as JPEG/PNG (`/api/library/cover/{track_id}`).

## 7. Web interface & API

- UI embedded in the binary (rust-embed): no external file server.
- **REST v1** (`/api/...`) + **WebSocket** `/ws` (real-time state).
  Full contracts: [API.md](API.md).
- Authentication: v1 = trusted LAN (bind `0.0.0.0:3000` by default,
  restrictable via `--host`) ; v1.1 = optional token.
- No CORS: the UI is served from the same origin. A request carrying an
  `Origin` whose host is neither `Host` nor `X-Forwarded-Host` gets a 403
  on the protected API, token or not (#589), and on the Subsonic API when no
  token is set (#1086).

## 8. Updates

- GitHub releases `v*` of the `mjcc30/auris` repo, assets `auris-<target>.tar.gz` (+ `.zip` Windows) + `checksums-<target>.txt` (SHA-256).
- Check every 6 h in the background. Auris never installs an update by itself:
  you install it from the web UI or with `auris update`, see
  [Updates](howto-updates.md).

## 9. Community plugins

A Volumio-like but open and declarative system: `auris-plugin.toml` manifest +
external process speaking JSON-RPC 2.0 over stdio. Full spec:
[PLUGIN_SYSTEM.md](PLUGIN_SYSTEM.md).

## 10. Performance budgets

| Metric | Target (Raspberry Pi 4) |
|---|---|
| Cold start → UI served | < 2 s |
| Web UI TTI | < 1.5 s |
| Idle memory (RSS) | < 150 MB |
| Library scan (local) | ≥ 20 files/s |
| WebSocket state latency | < 100 ms |

## 11. Storage

```
<data_dir>/            (default: ~/.local/share/auris, /var/lib/auris as a service)
├── config.toml        sources, DAC, volume, preferences (600 permissions)
├── library-covers/    pictures of the library, one file each
├── library.sqlite     SQLite database of the library (see ADR-0004), with
│                      library.sqlite-wal and library.sqlite-shm: to copy the
│                      database, stop Auris and take all of them
├── library.lock       keeps a second Auris away from library.sqlite
├── library/           sled database of an older Auris, kept after the conversion
├── library-convert/   only during the conversion from sled
├── plugins/           installed plugins
└── cache/             covers, artwork
```

## 12. Quality & compliance

- **TDD**: tests with the code, `cargo test` green mandatory (see CONTRIBUTING.md).
- **Coverage**: ≥ 80 % on non-UI crates (cargo-llvm-cov, report in CI).
- **Conventional commits** checked by cocogitto in CI.
- **Accessibility**: WCAG 2.1 AA (contrasts, keyboard focus, aria).
- **i18n**: fr + en (v1), translation files in `ui/src/i18n/`.
- **License**: AGPL v3 for all code ; plugins under an AGPL-compatible license.

## 13. Out of scope for v1 (non-goals)

What the product refuses is in the
[product requirements](PRD.md#6-what-auris-does-not-do). On the technical side:

- Tidal Connect and other DRM receivers — delegated to community plugins.
  (Spotify Connect is built in, through the separate `librespot` program.)
- Native mobile apps before v1.3 (the responsive web UI and the Subsonic apps do
  the work).
- Native DSD output (without DoP) via Windows ASIO (ALSA native DSD done, #756).
