# Beta testers — help shape Auris

Auris is in beta (v0.9.x): the core is stable enough for daily listening, but we need **real installations on real hardware** to catch what CI cannot see (USB DACs, NAS quirks, odd network setups). This page explains how to join and how to report what you find.

## 1. Install a beta build

Until v1.0.0, the only published release is the rolling **`nightly`** prerelease, rebuilt every night from `main` (#201, #285):

- **One-line install** (Linux, incl. Raspberry Pi — see [Install](install.md)):

  ```bash
  curl -fsSL https://raw.githubusercontent.com/mjcc30/auris/main/install.sh | sudo bash
  ```

- **Docker** (server / NAS): `ghcr.io/mjcc30/auris:nightly` — see [Install → Docker](install.md).
- **Standalone binaries** (Linux / macOS / Windows) and checksums: [`nightly` release assets](https://github.com/mjcc30/auris/releases/tag/nightly).

!!! warning "Nightly = moving target"
    A nightly can regress. Auris updates itself automatically from GitHub releases; to pin a version, disable auto-update (`auto_update = false` in `config.toml`, or the toggle in Settings → System) and reinstall the exact asset you want.

Check which build you run: **Settings → System** (version + git hash), or `auris --version`.

## 2. Test the features

Work through [the feature guides](GUIDES.md) — each one is a step-by-step test with the expected result. The most valuable feedback right now: Flow, Automix, karaoke « Sing », Classipod + Cover Flow, offline downloads, Multiroom, UPnP/DLNA, CamillaDSP, and playback on your specific DAC (DSD/DoP included).

## 3. Report a bug

Follow [Report a bug](BUG_REPORTING.md) — short version:

1. Open a [Bug report issue](https://github.com/mjcc30/auris/issues/new?template=bug_report.yml) (the form pre-fills version, OS and audio output).
2. Reproduce with debug logs: `AURIS_LOG=debug auris serve 2>&1 | tee auris.log`, attach the relevant excerpt.
3. **Censor before sending**: remove passwords, tokens, personal IPs and user paths from logs and screenshots. A report that leaks a credential gets closed and the credential must be revoked.

Feature requests and ideas go to [Discussions](https://github.com/mjcc30/auris/discussions) rather than issues.

## 4. What to expect

- The kanban is public: [project board](https://github.com/users/mjcc30/projects/2) — new issues are triaged there (`prio/p1` first).
- Nightly builds land every night; the [roadmap](ROADMAP.md) shows what is coming.
- Fixes for reported bugs usually ship in the next nightly(s) — watch the [nightly release](https://github.com/mjcc30/auris/releases/tag/nightly) notes.

Thanks for testing — every report makes the next build better.
