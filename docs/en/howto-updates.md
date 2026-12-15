# How to update Auris

## Release channels (#201, #285)

| Channel | What it is | Where |
|---|---|---|
| `nightly` (default) | Rolling prerelease rebuilt every night from `main` | GitHub release tagged `nightly` |
| `stable` | Semver `v*` releases | GitHub releases (published from v1.0.0 — #285) |

Until v1.0.0, only `nightly` is published. The `nightly` tag is **replaced** at
each build; the UI compares the first 8 chars of the commit sha to detect a new
build (e.g. `nightly-7fef8411`).

Every build is published only after a maintainer approves the run: the
publishing job runs in the `release` GitHub environment, which has a required
reviewer (#593). A merge on `main` therefore never reaches installs on its own.

## From the web UI

1. Open **Réglages → Système**. The **Mise à jour** row shows the installed
   version, the channel (select `stable` / `nightly`) and the last check.

   ![Settings → System](../assets/screenshot-settings-system.png)

2. Click **« Vérifier les mises à jour »**. If a version is available, a green
   badge appears on the **Système** row:

   ![Update available badge](../assets/screenshot-update-badge.png)

3. Click the row: the update modal opens with the release notes and the
   **« Mettre à jour »** button.

   ![Update modal](../assets/screenshot-update-modal.png)

4. Confirm: a progress bar runs with **« N'éteignez pas l'appareil »**. The
   backend downloads the binary, replaces it and restarts itself.

5. While the server restarts, the UI shows the **« Connexion perdue »** overlay
   and **reconnects automatically** as soon as the backend answers again
   (#380) — no manual refresh needed. If the device reboots or updates, this
   can take a few minutes.

   ![Connection lost overlay](../assets/screenshot-conn-lost.png)

## From the CLI

```bash
auris update     # check + apply an update from GitHub releases
auris version    # e.g. auris 0.9.0 (nightly-164-g9910b0d, build 2026-12-09 14:18 UTC)
```

The full CLI reference (with real captured output) is on the
[CLI reference](cli.md) page.

## Automatic updates

`auto_update = true` (default) in `<data-dir>/config.toml`: on startup Auris
checks GitHub and can apply the update with no interaction. Disable with
`--no-auto-update` or `AURIS_AUTO_UPDATE=false`.

## Switching channel in config.toml

```toml
update_channel = "nightly"   # or "stable" — the UI persists the select here (#309)
```
