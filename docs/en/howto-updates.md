# How to update Auris

## Release channels (#201, #285)

| Channel | What it is | Where |
|---|---|---|
| `nightly` | Rolling prerelease rebuilt every night from `main` | GitHub release tagged `nightly` |
| `stable` | Semver `v*` releases | GitHub releases (published from v0.9.1 on, #285) |

An install follows the channel named in its `config.toml`. Without one, a stable
build (made from a `v*` tag) follows `stable`, and any other build (nightly, or
compiled by you) follows `nightly` (#971). The first start of a new install and
every setting saved from the UI write the channel in use to `config.toml`; from
then on it stays the same, whichever build you install.

The `stable` channel starts with v0.9.1. The `nightly` tag is **replaced** at
each build. A nightly is offered when its commit differs from the one of the
installed build (e.g. `nightly-7fef8411`), but never when that commit is older
(#971). A nightly published before this rule does not give the date of its
commit, so it can still be offered to a newer build.

Every build is published only after a maintainer approves the run: the
publishing job runs in the `release` GitHub environment, which has a required
reviewer (#593). A merge on `main` therefore never reaches installs on its own.

## First start after the change of database (#1166)

Auris up to 0.9.1 keeps its library in the `library/` folder. The first start of a
newer one copies it to a new database, `library.sqlite`, before the interface
answers. Nothing is asked.

- It needs free space of three times the size of `library/`, plus 64 MB. With less,
  Auris goes on with the old database, says so in the log, and tries again at the
  next start.
- The old folder is not changed, and is kept for two releases.
- Going back to an older version: it opens the old folder, so the library is as it was
  before the update. It does not see what was changed since, such as new favorites.
  Updated again, Auris shows its own library, without what the older version changed,
  and says so in the log.
- To take your favorites, playlists, ratings and history from one to the other, use
  **Settings → Backup**, which works in both directions.

## First start after the cover change (#935)

After the update that contains
[#935](https://github.com/mjcc30/auris/issues/935), the first start moves the
covers out of the library index, once, in the background. On a Raspberry Pi with
16,600 tracks on an SD card it took about 7 minutes and wrote 9.4 GB; the first
answer came after 14 seconds, and some covers may be missing until the move
ends. It needs 512 MB of free disk space: with less, nothing is moved, the
covers are still shown and Auris tries again at the next start. Going back to an
older version keeps tracks, playlists and favorites, but loses the covers until
a scan.

## From the web UI

1. Open **Settings → System**. The **Update** row shows the installed
   version, the channel (select `stable` / `nightly`) and the last check.

   ![Settings → System](../assets/screenshot-settings-system.png)

2. Click **“Check for updates”**. If a version is available, a green
   badge appears on the **System** row:

   ![Update available badge](../assets/screenshot-update-badge.png)

3. Click the row: the update modal opens with the release notes and the
   **“Update now”** button.

   ![Update modal](../assets/screenshot-update-modal.png)

4. Confirm: a progress bar runs with **“Do not turn off the device during the update.”**. The
   backend downloads the binary, replaces it and restarts itself.

5. While the server restarts, the UI shows the **“Connection lost”** overlay
   and **reconnects automatically** as soon as the backend answers again
   (#380) — no manual refresh needed. If the device reboots or updates, this
   can take a few minutes.

   ![Connection lost overlay](../assets/screenshot-conn-lost.png)

System installs (`.deb`, `.rpm`, `install.sh --system`, disk images) update this way
after 0.9.1. **A system install of 0.9.1 or older must be updated by hand once**: install
the new package, or run `install.sh` again (#984). When an install cannot update itself
(on Windows after the installer, or without `sudo`), the release notes start with what
to do, and nothing is downloaded.

## From the CLI

```bash
auris update     # check + apply an update from GitHub releases
auris version    # e.g. auris 0.9.0 (nightly-164-g9910b0d, build 2026-12-09 14:18 UTC)
```

The full CLI reference (with real captured output) is on the
[CLI reference](cli.md) page.

## Update checks

Auris never installs an update by itself. With `auto_update = true` (default) in
`<data-dir>/config.toml`, the server checks GitHub every 6 hours and only writes
a line to its log when an update is available. You install it from the web UI or
with `auris update`. Turn this check off with `--no-auto-update` or
`AURIS_AUTO_UPDATE=false`; the web UI still checks when you open it.

## Going back to an older version

Auris does not do it by itself. First make a backup in **Settings → Backup**. Then, with
0.9.2 as the example (the packages are on its
[release page](https://github.com/mjcc30/auris/releases/tag/v0.9.2)):

- **Debian**: `sudo apt install --allow-downgrades ./auris_0.9.2-1_amd64.deb` (the
  `arm64` package on a 64-bit Pi).
- **Fedora**: `sudo dnf downgrade ./auris-0.9.2-1.x86_64.rpm`.
- **Docker**: the tag `ghcr.io/mjcc30/auris:0.9.2` instead of `latest`.
- **Archive, portable Windows**: stop Auris and replace the program.

On Debian 12 and Raspberry Pi OS 12, do not go back on ARM: the ARM programs of 0.9.1
and 0.9.2 do not start there (#1223).

With `auto_update`, Auris only says that a newer version exists; it does not install it.

Between 0.9.2 and 0.9.3, no data is lost. To go back to 0.9.1 or older, first read
[the change of database](#first-start-after-the-change-of-database-1166).

## Switching channel in config.toml

```toml
update_channel = "nightly"   # or "stable" — the UI persists the select here (#309)
```
