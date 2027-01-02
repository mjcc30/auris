# Features — Auris (MoSCoW)

Priorities per milestone (see [ROADMAP.md](ROADMAP.md)). Each feature = a
kanban ticket with acceptance criteria (see [USER_STORIES.md](USER_STORIES.md)).

## Must have — v0.1.0 (MVP)

- [x] Single cross-platform binary (Linux x86_64/arm64, macOS, Windows) — multi-target release build in CI (#1)
- [x] Local file playback without resampling: FLAC, WAV, AIFF, CAF, M4A (AAC/ALAC), MP3, AAC ADTS, OGG Vorbis, WavPack (.wv), DSF/DFF (DSD64/128/256 via DoP)
- [x] ffmpeg fallback for formats outside symphonia (Opus, WMA, APE, TTA, Musepack) — binary detected via `AURIS_FFMPEG`/PATH, installed by `install.sh`
- [x] USB DAC output via cpal (ALSA / CoreAudio / WASAPI) + WASAPI exclusive bit-perfect on Windows (#6, #60)
- [x] Embedded web UI, Spotify-like (dark), mobile-first responsive (#3)
- [x] REST API v1 + WebSocket real-time state (#2)
- [x] Queue, play/pause/stop, next/previous, seek, volume, mute,
      repeat (off/all/one), shuffle
- [x] Output device (DAC) selection from the UI — list of **all** audio hosts, hot re-scan (refresh button), star on the default
- [x] **Persistent audio output**: the chosen DAC and the mode (`local`/`browser`) are written to `config.toml` and restored at startup — the output no longer follows Windows' default device when it changes; picking a DAC switches playback back to local even in "Play here" mode; unknown name → 400 with the list; DAC unplugged at startup → fallback to the default output with a warning; DAC switched off then on again → reported, then used again automatically a few seconds after it is back on the USB bus
- [x] **Frictionless launch** (double-click the .exe): browser auto-opens on the UI (`--no-open` / `AURIS_NO_OPEN` to disable), **single instance** (a second launch just opens the browser on the existing instance), `auris shortcut` installs a Desktop shortcut + a Windows startup entry
- [x] CLI: `serve`, `version`, `audio-devices`, `usb-devices`, `shortcut`, `update` (#48)
- [x] CI: fmt, clippy, tests, coverage, conventional commits (#9)

## Should have — v0.2.0 (NAS & library)

- [x] SMB/CIFS source to a NAS (Synology, QNAP, TrueNAS...) — writable (copy to the NAS)
- [x] Multiple sources: local folder (mounted NTFS), **USB** (removable disk detection), SMB, HTTP, UPnP/DLNA, webradio
- [x] UPnP/DLNA source (SSDP discovery, ContentDirectory browsing)
- [x] Webradios (m3u/m3u8) and direct HTTP URLs
- [x] Source scan, SQLite index, metadata + covers
- [x] Full-text search (global bar + library): results **artists + albums + tracks** ; album pages and **artist** pages (cover, albums, all tracks, "Play all")
- [x] Source management from the UI à la Nova (cards with a toggle, 2-column edit modal, add via local/USB/NAS/radio/HTTP tabs) — add/edit (PUT)/delete/enable, persisted in `config.toml`
- [x] UI compliant with the brand guidelines (dark theme `#121212`, accent `#D4AF37`, SVG icons, global search in the top bar)
- [x] **Tree explorer** in each source (grid or list, breadcrumb, play a whole folder) — **folder covers** (`/api/browse/cover`): the folder's `cover.jpg`/`folder.jpg`, else the embedded cover of the 1st audio file
- [x] **Import/export**: copy files/albums/folders from one source to another (e.g. NAS → USB stick), export as ZIP (file, folder or album)

## Must have — v0.3.0 (audiophile audio)

- [x] DSD64/128/256: DSF/DFF playback → 24-bit DoP to the DAC (up to DSD256) (#6)
- [x] DSD → PCM conversion (DSD64 to DSD512 → 88.2 kHz, low-pass at 28 kHz) for `dsd_mode = pcm` and for the outputs that cannot carry DoP (browser, Cast) (#753)
- [x] Native DSD up to DSD512 (`dsd_mode = native`, Linux): raw `DSD_U32_BE` / `DSD_U32_LE` on the ALSA `hw:` card, no DoP and no resampling; explicit fallback to DoP (≤ DSD256), then PCM, with the reason shown (#756)
- [x] Gapless + adjustable crossfade between tracks (#37)
- [x] Reliable position/duration, precise seek (coarse + instant ffmpeg seek fallback #54)
- [x] Quality badge (PCM xx bit/xx kHz, DSDxx) in the UI + DoP banner (#59)

## Could have — v0.4.0 (plugins)

- [x] Community plugin system v1 (manifest + JSON-RPC stdio process) (#8)
- [x] Plugin registry (community index on GitHub) (#8)
- [x] Management UI: install/enable/disable/configure (#8)
- [x] Source, output, metadata plugin types (#8)

## Should have — v0.5.0 (Settings à la Nova)

- [x] `Settings` model persisted in `config.toml` (`[settings]`) + `GET/PUT /api/settings` (validation, 400 if invalid)
- [x] Playback settings hot-applied to the engine: volume curve (log/linear), max volume (caps the current volume), software volume mode / disabled (bit-perfect, gain 1.0), gapless, resampling off, DSD mode (DoP/PCM/native)
- [x] Appearance: dark / light / system theme, custom accent color `#RRGGBB`, optional background image
- [x] System: device name, timezone, storage usage (`/api/system/storage`), logs (`/api/system/logs`, last 400 lines), confirmed factory reset (`{"confirm":"RESET"}`), reboot/shutdown via `power_control` (on by default #534, 403 if explicitly `false`)
- [x] Settings page à la Nova: settings search + sections (Playback, Appearance, System, Network, Sources)
- [x] The player bar volume slider is hidden in bit-perfect mode

## Could have — v0.6.0 (open equivalents of Premium)

- [x] **"Play here"**: the current browser becomes the audio output — decoded PCM f32
      streamed as binary over `/ws/audio`, played in WebAudio (120 ms lookahead, resync on drift); `POST /api/player/output` toggles local/browser, the local DAC receives silence in browser mode; "Play on…" popup à la Manifest (Play here /
      Group / Cast / Other devices). **Browser fallback**: if no local audio device is available (e.g. WSL binary), "Play here" still
      works (PCM forwarded to the browser without cpal)
- [x] **Share links**: public `/share/<token>` link for a track, an album or a
      playlist — à la Nova mini HTML page with built-in player, audio stream
      `/share/<token>/stream[/<track_id>]`, public JSON `/api/public/shares/<token>`,
      revocation (`DELETE /api/shares/<token>`), optional expiration; "Share"
      buttons: player bar / album / playlist + list in Settings > Sharing
- [x] **MPD server** (`TCP 0.0.0.0:6600`, `mpd_port`): Home Assistant
      (MPD integration) and Music Assistant (provider) as native clients —
      see [home-assistant.md](home-assistant.md) (#110)
- [x] **Music apps settings**: Subsonic, MPD and DLNA switched on or off without a restart,
      with the address to copy — see [GUIDES.md](GUIDES.md) (#1087)
- [x] **Hardware remote control**: GPIO buttons (Raspberry Pi, gpiochip) and
      IR receiver (lircd) mapped to playback/volume — `[settings.hardware]`,
      see [hardware.md](hardware.md) (#43)
- [x] Multiroom / "Grouping" between Auris instances, sample-accurate sync (#23, #94)
- [x] **Chromecast (CastV2) output** (#28): mDNS discovery + CastV2 TLS channel, the
      decoded PCM is streamed live to the receiver (`/cast/stream`, `LOAD` `streamType:LIVE`
      on the Default Media Receiver) — "Cast" tile in the "Play on…" popup, persistent
      `cast:<name>` output, MPD `outputid 2`
- [ ] AirPlay / Roon Ready (RAAT) — #28 follow-up (hardware required)
- [~] Spotify Connect (librespot) + Tidal/Qobuz delivered (#24, #25) — validation with a real account remaining
- [x] Last.fm + ListenBrainz (scrobble) + MusicBrainz metadata, CD rip with whipper (#26, #27, #108)
- [x] **Sleep timer / wake-up + parametric equalizer**: one-shot sleep timer
      (auto-pause after N minutes), daily "HH:MM" wake-up in local time (restarts
      playback), countdown exposed via `GET /api/alarms` and badge in the player;
      10-band ISO EQ (31 Hz – 16 kHz, ±20 dB) in RBJ biquads hot-applied in the
      audio callback (local DAC and "Play here"), sliders in Settings > Equalizer
- [x] **"Now playing" panel** (Volumio Nova style): click the player bar cover →
      3-tab side panel — **Cover** (large cover, artist, album, format/year/genre),
      **Info** (artist Wikipedia bio cached in the library, album info, embedded file comment),
      **Lyrics** (synced LRC lyrics with the active line followed in real time; source:
      embedded USLT/LYRICS tag first, fallback [lrclib.net](https://lrclib.net) via
      `GET /api/lyrics/{track_id}` and `GET /api/infos/{track_id}`)

## Should have — v1.0.0 (stable)

- [x] **Installable PWA**: manifest + offline service worker, install offer
      on phones (a line that can be closed, again in Settings > System) (#898),
      **Media Session** (metadata +
      play/pause/next/prev/seek + position in the mobile OS controls) (#95)
- [x] **Docker / CasaOS / Yunohost**: official GHCR image + `docker-compose.yml`
      provided (#109)
- [x] Update check and install button, SHA-256 checksums (#7)
- [x] Turnkey install: `install.sh` Raspberry Pi + systemd unit. The Homebrew
      and winget packages are not published yet
- [x] Showcase site + documentation (GitHub Pages, auris.audio domain) (#10)
- [x] Optional token authentication on the API, Navidrome-style (#97)
- [x] Full fr/en i18n + community language packs (#96, #112)

## Won't have (v1)

- Multiroom, cloud accounts, DRM, native iOS/Android apps.
