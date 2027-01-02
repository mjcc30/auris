# Roadmap — Auris

Who Auris is for, what must work and what it refuses:
[product requirements (PRD)](PRD.md).

GitHub milestones + kanban board: https://github.com/users/mjcc30/projects/2

## Deliveries — chronological order (oldest to newest)

Actual history of what has shipped (commit + ticket), for reference.

- **11/24** — `7223ad3` foundations + Auris engine (Rust workspace, PCM/DSD playback, web API, embedded UI, auto-update) · `cbe1ba0` multiple sources (USB/SMB/local/radio), tree view, ZIP import/export, playlists (#4, #5) · `4f076af` Nova-style UI compliant with the brand guidelines + source editing
- **11/25** — `26c8e96` Settings menu à la Volumio Nova (v0.5, #18) · `92c069b` "Play here": the browser becomes the audio output (#19) · `8fa6717` public share links `/share/<token>` · `8d738ca` sleep timer + wake-up + 10-band EQ · `1221c75` hot-plug DAC, "Play here" without a DAC, Browse covers, global search, artist page · `2183516` Volumio 4.245 parity spec → tickets #34–#46 · `e365358` "now playing" panel (Cover / Info / Lyrics) · `30c0346` ffmpeg fallback (Opus, WMA, APE, TTA…) + WavPack/CAF
- **11/26** — `5938a4b` + `c76a7fb` transparent DoP + WASAPI exclusive bit-perfect (Windows) · `40750fe` Browse à la Volumio (single click, ⋮ menu, recursive play) · `98cff98` web radios: endless playback, favorites, ICY metadata (#36) · `b3f6092` Radios tab à la Volumio, tiles + radio-browser.info (#67)
- **11/27** — `a72ccec` Nova-style home (rails, facets, enriched artist page #41) · `8e9cb54` i18n + community theme/language packs · `e07af3b` favorites (#68) · `c6d3aff` listening history (#69) · `a9d3359` "Pin anything" pinning (#70) · `8287980` Nova-style grouped search (#71) · `884e4a9` accent presets + light theme (#72) · `c1cee1d` extended album credits (#73) · `0d17ecd` library stats (#74) · `4ac73e9` Signal path à la Roon (#77) · `31fcd2b` Volumio-style REST API v1 `/api/v1` (#76) · `d9c415c` line-in source (#75) · `100a3f5` editorial radios + artist radio (#78) · `22536cf` community packs in the UI · `21c15d4` RSS/iTunes podcasts (#81) · `e131a3d` multi-source semantic super search (#38) · `824af19` HDMI "from afar" display (#42) · `e12c47c` Settings→Network page (#44) · `465e057` LAN multiroom / grouping (#23) · `eccecf7` Auris advertised as a DLNA speaker (#35) · `024f9f0` full UPnP/DLNA source (#11) · `7804f49` Last.fm + MusicBrainz page (#26) · `436e903` crossfade + gapless preload (#37) · `6bf9aab` R128 loudness normalization (#37) · `c267574` config backup/restore ZIP + WebDAV (#40) · `5fbaf49` community plugins v1 (#8) · `5de16bb` CD rip via whipper (#27) · `6cba834` Spotify Connect via librespot (#24) · `31a0c0e` + `50c388a` Qobuz + Tidal sources (#25) · `032458b` Volumio socket.io compatibility (#45) · `68ed582` turnkey packaging (.deb/.rpm/brew/winget/Inno/flatpak/nix) + disk images (#12, #46) · `dafcb22` CamillaDSP bridge (#82) · `65668bb` Internet Archive + Deezer previews sources (#84, #85) · `be51a95` Subsonic API `/rest` (#79) · `73bacab` MPD server port 6600 (#80) · `87dfcf8` Jamendo CC source (#86) · `895ef5c` YouTube source via yt-dlp (#87)
- **11/28** — `09e18b2` K7-style radio recording, auto split per ICY title (#101) · `888ce1a` Roon-style artist page: MusicBrainz + Wikipedia + gallery (#102) · `bbbb689` extended OpenSubsonic: scrobble, star, getStarred2, getRandomSongs (#103) · `ee339f3` FR comparison "alternatives to Volumio/moOde/Navidrome/Roon" + SEO README (#104) · `e0e2d3b` Instant Mix from a track/album/artist (#105) · `067b282` "track first" workflow: ⋮ menu per track, auto queue, reorderable playlists (#106) · `629e39d` offline PWA: SWR covers, cached state, offline banner (#107) · `3d69e94` self-hosted ListenBrainz scrobbling + listening stats by period (#108) · `98a6e5f` official GHCR Docker image + CasaOS + Yunohost (#109) · `9b46a46` MPD server for Home Assistant / Music Assistant + doc (#110) · `cf93957` SEO: positioning of the name "auris" (#111) · `52cf6de` WCAG accessibility + i18n audit (#112) · `68d97e3` installable PWA + full Media Session (#95) · `7edf262` GPIO buttons + lircd IR remote (#43)

## v0.1.0 — MVP (2026-12-31)

Single binary, local PCM playback, embedded Spotify-like web UI,
REST API v1 + WS, CLI, full CI (fmt/clippy/tests/coverage/commits).
*Exit: `cargo build --release` produces a working binary on 5 targets.*

## v0.2.0 — NAS & library (2027-01-31)

SMB/UPnP/HTTP sources, scan + index + search + covers,
source management in the UI.
*Exit: playback from a Synology/QNAP NAS without advanced manual configuration.*

## v0.3.0 — Audiophile audio (2027-02-28)

DSD64–256 via DoP, gapless, DAC selection, quality badges.
*Exit: DSD256 played bit-perfect on a DoP-compatible DAC.*

## v0.4.0 — Community plugins v1 (2027-03-31)

Manifest + JSON-RPC stdio protocol, `auris-plugins` registry, management
UI, Rust SDK + Python/Go examples.
*Exit: a third-party plugin installed and working in < 5 min.*

## v1.0.0 — Stable (2027-04-30)

Self-update from the web UI, turnkey install (install.sh RPi/systemd, brew, winget),
showcase site + doc on GitHub Pages (auris.audio domain), optional access
token, fr/en i18n, audited AA accessibility.
Also what is left of the "should fix" findings of the 2026-12-15 audit
(`PONYTAIL_AUDIT.md`): poisoned locks in `auris-web` (#612, #614) and unused
`pub` items (#624). The split of `auris-web` (#619-#623) is done (#1116).
Findings #608-#611, #613 and #615-#618 are done. Published `v*` releases and the
`stable` update channel do not wait for 1.0: they come with [v0.9.1](#v091-fixes-and-stable-channel).
*Exit: the criteria of [PRD section 7](PRD.md#7-when-v10-is-ready), first for a
release candidate, then for 1.0; followed by the public announcements and the
official packages. The date above is a day to take stock, not a promise.*

## v0.5.0 — Settings à la Nova (2027-06-30)

Parity with the **Settings** menu of Volumio Nova, implemented in-house:

- **Playback**: volume curve (logarithmic/natural), max volume, volume
  mode (software / hardware / bit-perfect disabled), resampling (off by default,
  soxr option), DSD mode (DoP / PCM), gapless on/off, ALSA mixer control.
- **Appearance**: dark / light / system theme, accent color, wallpaper,
  fr/en language, HDMI "display mode" (cover + time readable from afar).
- **Network**: hostname, static IP (Linux), WiFi hotspot mode (Linux), proxy.
- **System**: device name, update (already done), reboot / shutdown,
  downloadable logs, factory reset, storage usage, timezone.
- **Sources**: the toggles of Nova's Sources page (metadata, CD rip,
  digital inputs, Connect) — the sources themselves are already there.
- Settings page with **settings search** (like Nova: type "volume" →
  the direct setting).

*Exit: complete, persisted, searchable Settings menu.*

## v0.6.0 — Open equivalents of Premium features (2027-08-31)

AGPL constraint: no DRM or licensed API — only open protocols or community
integrations with a user account:

- **"Play here" (done)**: pseudo "Browser" output — decoded PCM f32 streamed as
  binary over `/ws/audio`, played in WebAudio on the UI side; popup à la Manifest
  (Play here / Group / Cast / Other devices).
- **Share links (done)**: `POST /api/shares` creates a public
  `/share/<token>` link (track / album / playlist) with mini HTML page + audio
  stream (`/share/<token>/stream[/<track_id>]`), revocation and expiration; "Share"
  buttons (player bar, album, playlist) + management in Settings > Sharing.
- "1st party" plugins: Last.fm (scrobble + "like"), Spotify Connect
  (librespot, MIT), AirPlay, Roon Ready (RAAT), Chromecast, Tidal/Qobuz via their
  public community APIs (user subscription required).
- Synchronized multiroom (SnapCast-style) between several Auris instances.
- "Super search": simultaneous search across all sources + services.
- Endless radio playback, config backup/restore (local ZIP or WebDAV).
- CD ripping (via `whipper`/AccurateRip on Linux), credits/metadata (MusicBrainz).
- **Sleep timer / wake-up + equalizer (done)**: one-shot timer (auto-pause),
  "HH:MM" wake-up in local time, `GET /api/alarms`; 10-band RBJ biquad EQ hot-applied
  (DAC + browser), settings in `playback.sleep_timer` / `playback.wake_time`
  / `playback.eq`.

*Exit: a working plugin ecosystem + basic multiroom.*

## v0.7.0 — Podcasts & editorial (tagged)

- Podcast subscriptions (RSS), episodes, playback in the queue, dedicated page.
- Web radios: endless playback, search, favorites.
- Volumio-style REST API v1 (`/api/v1/*`, #76) for third-party apps.

## v0.8.0 — Free account-less sources (tagged)

- **Internet Archive** (#84): popular, recent additions, search, direct playback.
- **Deezer 30 s previews** (#85): chart + search via keyless API.
- Auto-add of both sources on new installs.

## v0.9.0 — Safe beta: security, data, real-time audio (tagged)

**Versioning policy**: **v0.9.0 is the beta
release** (GitHub milestone "v0.9.0 - Beta sûre") that ships the security,
data-loss and real-time audio fixes of the 2026-12-15 audit; `v0.9.x` versions
such as v0.9.1 fix it;
**v1.0.0 is reserved for final verification after beta testing** (tag cut
only when everything is validated).

**Tagged 2026-12-19**: the milestone closed with 113 issues and none open; see the
[v0.9.0 release notes](RELEASE-NOTES-0.9.0.md).

Shipped in this beta:

- **Subsonic server API v1 read-only** (#79) on `/rest/*`: ping, artists,
  albums, search3, playlists, coverArt, stream (Range/206). Since v0.9.1, tried with
  Symfonium, Tempus, Chora and Outro; other apps should work, not tried.
- **MPD server v1** (#80) on a dedicated TCP port (`mpd_port`, default 6600): ~40 commands
  (play/pause/stop/seek/setvol/playlistinfo/add/lsinfo/search/outputs…). Since v0.9.1,
  tried with M.A.L.P.; other apps should work, not tried.
- **Jamendo source** (#86) `kind = "jamendo"`: full Creative Commons music via the
  v3.0 API (`client_id` free, developer.jamendo.com) —
  search + tracks of the month; without `client_id` the source stays disabled
  with a clear message. Added disabled by default, "Jamendo (CC)" tab
  in the source form.
- **YouTube source via yt-dlp** (#87) `kind = "youtube"`: trends + `ytsearch:`
  search + `bestaudio` playback, without a Google account (public content).
  `yt-dlp` binary resolved via `AURIS_YTDLP` then PATH; clear message if
  missing. Auto-added enabled; Auris fetches `yt-dlp` at the first YouTube use.
- **Volumio socket.io API v1.7.4** (#45): Engine.IO v3 EIO=3 compatibility (polling +
  websocket) — getState/getQueue/play/seek/setVolume/repeat/shuffle/queue… and push
  `pushState`/`pushQueue`; verified live.
- **CamillaDSP bridge** (#82): probes and drives a CamillaDSP instance over its
  websocket (`GetVersion`/`GetStatus`/`GetConfigNames`/`SetConfigName`); delegates
  processing (FIR/convolution) by routing the stream to the capture device
  (loopback mode) or a FIFO (pipe mode, PCM f32le), with fallback to the
  internal DSP if the instance is unreachable. UI: "CamillaDSP" card in
  Settings (mode, ws URL, capture, profile selector, status) + DSP stage in
  the Signal Path. API: `/api/camilla/status|profile|refresh`.
- **Complete turnkey packaging** (#12): `install.sh`/`uninstall.sh` (RPi + systemd),
  `.deb` (amd64/arm64) and `.rpm` (x86_64/aarch64) packages published on every release with
  `checksums.txt` and `.sha256`, optional GPG signature (secrets), Homebrew formula
  (`packaging/brew/auris.rb` + tap `mjcc30/homebrew-auris`), winget manifest
  (`packaging/winget/mjcc30.Auris.yaml` → PR `microsoft/winget-pkgs`), Windows `.exe`
  installer (Inno Setup), Flatpak bundle, Nix flake, auto-update scripts
  (`update-formula.py`, `update-manifest.py`, `update-spec.py`, `update-iss.py`,
  `update-flatpak.py`, `update-nix.py`), lint `packaging/lint.py` in CI.
- **Ready-to-flash disk images** (#46): `packaging/image/build-image.sh` + workflow
  `image.yml` — validated in CI (run of 2026-11-27): `auris-pc-v0.8.0.img.xz` (bootable Debian x86_64)
  and `auris-rpi-v0.8.0.img.xz` (Raspberry Pi OS Lite arm64, ssh on first boot),
  published with `.sha256` on the release.
- Side note: **YouTube Music plugin (Google account + cookies)** in a separate
  plugin repo (category `source`, manifest `auris-plugin.toml`) — see dedicated issue.

Scope delivered by the milestone (v0.9.0, re-planned 2026-12-15 from `PONYTAIL_AUDIT.md`),
in this order:

1. **Security and distribution**: human approval before the nightly is
   published (#593), no `cmd /C` (#591), no permissive CORS and no secrets in
   `GET /api/settings` (#588), safe `pr-screenshots` workflow and SHA-pinned
   actions (#592), MPD password and line limit (#602), signed updates (#530).
2. **No data loss**: atomic `config.toml` writes (#596) and data files (#600),
   alarm that fires only in its minute (#601), underruns not counted as
   playback (#607), Qobuz `request_sig` (#580), shuffle/repeat (#562),
   Archive.org stream cache (#578).
3. **Real-time audio path**: one DSP function (#618), then no lock, panic or
   allocation in the callback (#603), poisoned locks tolerated in the player (#613).

Features left in the former "all remaining backlog" milestone moved to v1.1-v1.3
below. #28 is closed (Chromecast shipped in !532, AirPlay/RAAT in #533).
See the chronological history at the top of this page for what has already shipped.

## v0.9.1 — Fixes and stable channel

Fixes on top of the beta, listed in the [changelog](CHANGELOG.md). It brings back
GitHub releases with packages (`.deb`, `.rpm`, Flatpak, Windows installer,
standalone binaries), which the `stable` update channel follows. The releases
v0.6.0 to v0.8.0 were withdrawn on 2026-12-06 (#285), and v0.9.0 was only
published as a Docker image.

## v0.9.2 — Fixes

Fixes, listed in the [changelog](CHANGELOG.md): the library on SQLite (#1166),
updates from Settings on Linux system installs (#984), Bluetooth on Linux (#1107),
HLS web radios (#1145) and pages on phones (#1133).

## v0.9.3 — Fixes

The ARM programs start on Debian 12 and Raspberry Pi OS 12 (#1223); see the
[changelog](CHANGELOG.md).

## Post-v1.0.0 — roadmap (2027 H2)

Music first since 2026-12-30: the [PRD](PRD.md) puts music and the household
before the other uses. Within a milestone, items are ordered by WSJF
(user value + risk reduced) / (dev effort + CI cost), oldest
issues first. Each milestone has an exit criterion. Idea sources: the Readest
audit of 2026-12-13 (readest/readest — AGPL-3.0 on both sides, so code reuse is
license-compatible with attribution; see issues #528-#531), the open backlog
(#24, #28, #163, #219, #220, #403) and the Volumio parity spec.

### v1.1.0 — Household, search and library (2027-06-30)

- **The household**, in this order, each step needing the one before:
  phone playback with the screen locked, proved on real phones (#992); listen
  on a phone without touching the DAC (#993); ask before taking over the DAC
  (#994); profiles, roles and passwords (#995); favorites and history for each
  person (#996); one key per person for music apps (#997).
- **Full-text search over SQLite FTS + diacritic folding + bench** (#529, FTS5
  index #631): replaces the custom sled search in `auris-library` (port of
  Readest's `librarySearchIndex.ts` + `utils/containsSearch.ts` + `bench/`).
- **Missing albums** (#1068): search an album, keep it on a wish list, Lidarr
  behind when there is one.
- **Library and playback**: tag editor (#569, later, simple first), m3u/m3u8
  import/export (#570), playback speed (#564), left/right balance (#565),
  in-track bookmarks (#571), load-time measurement and latency (#584, #585,
  #586). Signed updates (#530) moved to v0.9.0.
- Bluetooth output #34 merged (`96d13f9`, PR !527).

*Exit: two people listen at once without disturbing each other, each with their
own favorites, playlists and history; search < 100 ms over 100k tracks,
accent-insensitive; an album asked in Auris arrives through Lidarr and plays.*

### v1.2.0 — Connected listening (2027-09-30)

- **CRDT cross-device sync via WebDAV/S3** (#531): queue, playlists, playback
  position and settings converge across Auris instances; **playback handoff**
  between devices (feeds #24).
- **Cast with Range/206** (#28): the DLNA renderer serves byte ranges (port of
  Readest's `media_proxy.rs` pattern: per-launch secret + origin allowlist,
  anti-SSRF); **AirPlay/RAAT** remains (Chromecast shipped in !532).
- **Spotify Connect** (#24) finalized on top of the handoff work; Spotube-style
  matching (#582); AirPlay/RAAT output (#533); pause when headphones or
  Bluetooth disconnect (#568).
- **LocalSend** LAN transfer between Auris devices or from a phone (the pinned
  `localsend` Rust crate Readest uses).
- Perf pass: server-side cover thumbnails + cover cache (port of
  `cover_thumbnail.rs` + `opds/cover.ts`), incremental scan by mtime
  (`dir_scanner.rs`).
- **Household extras** (#998): quiet hours, party mode, guest pass, mobile data.
- **Several servers**: one library view across them (#1001); a role for each
  device and a direct link between devices (#1137).

*Exit: two Auris instances converge on the same queue after concurrent edits;
handoff resumes at the exact position; a Chromecast can seek; a Raspberry Pi
without a library plays the music of another device, bit-perfect (#1137).*

### v1.3.0 — Mobile, car & community (2027-12-31)

- **Companion mobile app (Tauri v2 Android/iOS)**: remote control + output
  endpoint; **Android Auto / CarPlay** media app (Readest's mobile playbook:
  SAF all-files access, `carPlaySession.ts`); sign-in-with-Apple + IAP for
  store distribution.
- **Synced lyrics v2 (TTML/SMIL) with word-by-word highlight** for karaoke
  (port of Readest's `parseSmil.ts` + `NarrationClock`); Auris is LRC-only today.
- **Car mode** (#567) as the remote-control view, audio visualizers (#566).
- **Community hub** (#403): Obsidian-style "Community" nav
  (modules / plugins / themes).
- **Media Session v2** on the web PWA (lock-screen metadata + controls,
  `libs/mediaSession.ts`).

*Exit: Auris remote-controllable from a phone; Android Auto shows the library;
karaoke highlights word-by-word on TTML lyrics.*

### Later, after the music (not versioned)

- **Audiobooks — Audiobookshelf + OPDS audio source** (#528, #626, #627, #628):
  chapters as tracks, resume, Range/206 streaming straight to the origin,
  per-source self-signed TLS opt-in (port of Readest's
  `services/audiobookshelf/`, `services/opds/audioStream.ts`,
  `services/audiobook/mapping.ts`). Playback speed (#564) and resume position
  (#571) also serve podcasts and stay in v1.1.

*Exit: an audiobook from a self-hosted Audiobookshelf server plays chapter by
chapter with resume.*

### Standing items (not versioned)

- **#163** GitLab mirror + self-hosted runners — owner-side actions pending
  (PAT write_repository, unprotect `main` on the mirror).
- **#219 / #220** governance + license strategy — blocked on funding decisions.
- Ideas kept from the former "Beyond" list: native DSD on Windows ASIO (ALSA done, #756),
  auto-restart after update, sandboxed UI plugins, EQ as a plugin.

Versioning policy after v1.0.0: a minor release ships when its exit criterion is
met (no date pressure); security fixes (updater, auth) ship immediately as
patch releases — Expedite class per AGENTS.md.
