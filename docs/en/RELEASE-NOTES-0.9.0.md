# Auris v0.9.0 — Safe beta (2026-12-19)

v0.9.0 is the **beta release**: it ships the security, data-integrity and
real-time audio fixes of the 2026-12-15 audit, plus everything merged since
v0.8.0 (654 pull requests). The GitHub milestone "v0.9.0 - Beta sûre" closed
with 113 issues. These notes are curated; the full list is linked at the end.

## Security

- Requests coming from another origin are refused and the permissive CORS is gone
  (#588, #589, PR #660).
- Every secret is masked in `GET` and `PUT /api/settings` (#590, PR #705), and
  the secrets of the sources are masked and kept when a source is edited
  (#739, PR #744).
- MPD requires the access token and bounds the line length (#602, PR #699).
- librespot and whipper are launched without `cmd /C`, which removes a
  command-injection path on Windows (#591, PR #652).
- The nightly publication waits for a human approval (#593, PR #641); the
  `pr-screenshots` workflow no longer runs PR code with a token (#594,
  PR #645); third-party actions are pinned by SHA (#595, PRs #642, #646).
- Config restore validates then writes `config.toml` atomically (#702, PR #711).

## Data and integrity

- `config.toml` is written atomically (#596, #597, PR #690); an unreadable
  file is never overwritten (#598, PR #698); load-modify-save goes through one
  shared lock (#599, PR #704).
- The radios, podcasts, multiroom and downloads JSON files are no longer
  overwritten after a corruption (#600).
- The alarm only rings in its scheduled minute (#601, PR #678).
- Library search ignores case and accents (PR #695).
- The library scan runs in parallel with live progress (#319, PR #335).
- A partial cache file is purged after a disk error (#722); remote playback
  falls back to direct streaming when the disk cache fails (#643, PR #720).

## Audio and playback

- **Native DSD output on Linux (ALSA) up to DSD512** (PR #789), with a setting
  and an exact Signal path (#794, PR #799); a DSD stream shows its real rate
  (#754, PR #758) and is converted to PCM for the browser output (#753, PR #760).
- **Codec field** in the audio format and a FLAC badge (#727, PR #797).
- Real-time audio path: no unwrap in the callback (`try_read`, PR #716), EQ
  chain built off the audio thread (#605, PR #717), buffers allocated once
  (#606, PR #718), poisoned locks tolerated in the player (#613, PR #719),
  karaoke + EQ in one function (#618, PR #694).
- Underruns no longer count as playback (#607, PR #700).
- Going back from "Play here" to the local DAC reopens it (#656, PR #658).
- Shuffle, repeat and seek made reliable, service-worker cache versioned
  (#562, PR #721).
- Disk cache and pre-roll for remote streams such as archive.org (#578,
  PR #583); faster start of archive.org tracks (PR #687).
- The SMB worker no longer starves its runtime, which froze NAS playback
  (#655, PR #657).

## Sources

- **Qobuz**: token mode playback fixed (PR #696), `request_sig` (#580),
  title, artist and album kept (#714, PR #726), token connection (#289,
  PR #341), play.qobuz.com parity (#510, PR #511) and editorial rails on the
  home page (#83, PR #518); a mock integration test and an honest format
  badge landed with PR #780. The login by user/password could not be
  confirmed without a real account: the error points to the token login.
- **Internet Archive**: format and DSD filters, direct access by URL (#150,
  PR #292), full track tags (#664, PR #764), format chips in Browse
  (#552), item actions in Browse (PR #805).
- **Spotify links** (#582): play a link through the embed page (PR #749), find
  the tracks on the other sources (PR #759) and on archive.org (PR #766), play
  a link from the other sources (PR #777), Spotify links in Search (PR #804).
- Tidal: OAuth PKCE sign-in (#290, PR #291) and tidal.com parity (#514, PR #515).
- Chromecast (CastV2) output (#28, PR #532) and Bluetooth output (#34, PR #527).
- Albums inside `.zip` archives, read on the fly or extracted (#152, PR #295).

## Signed updates (minisign)

- Nightly archives are signed with minisign and the updater verifies the
  signature with a key compiled into the binary before writing anything (#530,
  PRs #735, #751).
- The nightly version comparator is base-aware (#530, PR #778).
- One-click update from Settings (#309, PR #310); user-level install without
  root, cross-platform (PR #424); Windows update fixed (#738).

## Interface

- Browse: "All sources" root (#160), pinned rail (#174), a Back button that
  returns to the search (#671, PR #763), real source tree in the breadcrumb
  (#317, PR #333).
- Search v2 with chips, filters and sort (#477, PR #488); results sorted by
  source with a source icon per result (#767, PR #776).
- Nova-style shape tokens, modals, empty states and queue (PRs #433–#438,
  #432); Gold & Black rebrand (#417).
- Accessibility: WCAG 2.1 AA contrast on all themes and an axe-core audit
  (#216, PR #350), adjustable text size (#178, PR #304), "Advanced" settings
  per card (#215, PR #343), keyboard shortcuts (#176).
- First-screen budget under 250 KB gzip with lazy views (#177, PR #303).
- Settings split by domain (#644, PR #752).

## Platforms and CI

- Release targets: Linux x86_64/aarch64/armv7, macOS aarch64 and Windows
  x86_64, plus `.deb`, `.rpm`, the Windows installer and a Flatpak bundle.
- Multi-arch Docker build in parallel (#490, PR #491); release jobs only run
  on version tags (#163).
- Mutation testing hardened on self-hosted runners (PRs #709, #710, #782, #800).
- `power_control = true` by default (#534).
- Per-PR preview on Pages in demo mode (#480, PR #489).

## Tooling

- One command for all checks: `python tools/check.py` (PR #686).
- Projections: sources registry and CI jobs (PR #659), enforced crate
  dependency rules (PR #683).
- UX/UI/DX score with a ratchet and front coverage (#479, PR #483).
- Agent benchmark suite for code and review (PR #807).
- `verify_sha256` and `to_hex` centralised in `auris-core` (PR #806).

## Breaking changes and things to know

- **Nightly channel**: updates are refused unless the minisign signature of the
  archive matches the key embedded in the binary; there is no sha256 fallback
  (PRs #735, #751). Older builds without the key cannot update to a signed nightly.
- **Qobuz**: the token connection is the supported one (#580); the
  user/password login is unconfirmed.
- **Web API**: a request whose `Origin` differs from the `Host` is now refused
  (#589); secrets are no longer returned by `GET /api/settings` (#590).
- **MPD**: when an access token is set, MPD clients must send it (#602).
- v0.9.0 is the beta, `v0.9.x` versions fix it; v1.0.0 follows final verification.

Full list: [v0.8.0...v0.9.0](https://github.com/mjcc30/auris/compare/v0.8.0...v0.9.0).
