# Packaging & distribution

Auris is distributed in several forms, all built from the same
release binaries (assets `auris-<target>`):

| Method | File / location | Built by |
|---|---|---|
| One-liner script (RPi/Linux) | `install.sh` / `uninstall.sh` (repo root) | — (downloads the release) |
| `.deb` package (amd64, arm64) | `deb` job of `.github/workflows/release.yml` | CI |
| `.rpm` package (x86_64, aarch64) | `packaging/rpm/auris.spec` + `rpm` job | CI (`rpmbuild`) |
| Windows `.exe` installer (x64) | `packaging/windows/auris.iss` + `build-installer.ps1`: `installer-win` job (stable), Windows leg of `nightly.yml` | CI (Inno Setup) |
| Homebrew formula (macOS arm64) | `packaging/brew/auris.rb` | manual / tap `mjcc30/homebrew-auris` |
| winget manifest (Windows x64) | `packaging/winget/mjcc30.Auris.yaml` | PR to `microsoft/winget-pkgs` |
| Flatpak bundle (x86_64) | `packaging/flatpak/audio.auris.Auris.yml` + `flatpak` job | CI (`flatpak-builder`); Flathub via a dedicated PR |
| Nix package (linux x86_64/aarch64, darwin arm64) | `packaging/nix/flake.nix` | validated in CI (`nix` job), client-side build |
| Docker image (amd64, arm64) → GHCR | `Dockerfile` + `docker-compose.yml` + workflow `.github/workflows/docker.yml` | CI (`docker.yml`): `v*` tag/release → `latest` ; `main` push → `edge` |
| CasaOS app (custom) | `packaging/casaos/docker-compose.yml` | — (deploys the GHCR image) |
| Yunohost package (schema v2) | `packaging/yunohost/` (manifest + scripts + nginx conf) | manual (release binary) |
| Disk images (PC x86_64, RPi arm64) | `packaging/image/build-image.sh` | workflow `.github/workflows/image.yml` |

## Release cycle

1. Push a `vX.Y.Z` tag → `release.yml` builds the binaries (Linux gnu x86_64/aarch64/armv7,
   macOS arm64, Windows x64), the packages (`.deb`, `.rpm`, Windows installer, flatpak)
   and `checksums.txt`, then waits for the approval of the `release` environment.
   `docker.yml` builds the `ghcr.io/mjcc30/auris` image (amd64 + arm64) in parallel and
   waits for its own approval: approve `release.yml` first, then `docker.yml` once the
   GitHub release exists (#985).
   The `release.yml` run stops before the builds when the tag is not the version of
   `crates/auris/Cargo.toml`, or when [CHANGELOG.md](CHANGELOG.md) has no `## X.Y.Z`
   section: that section is the text of the release page and of the update window.
   A pull request that touches `release.yml` or the `flatpak`, `rpm` or `windows` folder of
   `packaging/` builds and opens the same packages, and publishes nothing (#988).
2. `image.yml` builds the disk images. Only a manual run, with the version, attaches them to
   the release; the weekly run keeps them as workflow artifacts.
3. Update the external package managers:

```bash
python3 packaging/brew/update-formula.py vX.Y.Z     # updates version/url/sha256 of the formula
python3 packaging/winget/update-manifest.py vX.Y.Z  # same for the winget manifest
python3 packaging/rpm/update-spec.py vX.Y.Z         # same for the RPM spec (also used in CI)
python3 packaging/windows/update-iss.py vX.Y.Z      # same for the Inno Setup installer
python3 packaging/flatpak/update-flatpak.py vX.Y.Z  # same for the flatpak-builder manifest
python3 packaging/nix/update-nix.py vX.Y.Z          # same for the Nix flake (3 assets)
```

4. Open the external PRs:
   - Homebrew: `gh repo create mjcc30/homebrew-auris --public` (once), then copy
     `packaging/brew/auris.rb` into `Formula/auris.rb` of the tap.
   - winget: PR on `microsoft/winget-pkgs`, branch `mjcc30.Auris-<version>`, file in
     `manifests/m/mjcc30/Auris/<version>/mjcc30.Auris.yaml`, validated with `winget validate`.

## Windows installer in the nightly (#1088)

The Windows leg of `nightly.yml` runs `packaging/windows/build-installer.ps1`, the script of
`installer-win`: it compiles the installer, installs it silently on the runner, checks the
installed program and writes `checksums-installer-win.txt`. When it fails, the leg fails and
no nightly is published. The installer is not signed: minisign covers only the `.tar.gz`
archives the updater reads.

The installer copies two programs (#1092). `auris.exe` is a console program. The shortcuts
and the start at login use `auris-launcher.exe`, which runs `auris.exe` without a window and
shows a message when it fails: alone, it runs `auris start --open`; "Stop Auris" runs
`auris stop`. The `.zip` holds both, the `.tar.gz` of the updater only `auris.exe`: keep these
commands working, an older launcher uses them after an update from the web page.

The start at login is in `HKLM`, for all accounts: the installer runs as administrator, whose
own `HKCU` may not be the one of the person who installs. The installer and the uninstaller
run `auris stop` first, then end what is left of the installed programs. A silent installation
does not start Auris again.

## System service: account, sound and removal (#1105)

The `.deb`, the `.rpm` and the disk images run Auris as `auris`, a system account they
create with `/var/lib/auris` as its home, unless an account of that name exists.

- **Sound**: `/dev/snd` belongs to `root:audio`. The unit gives the group to the service
  (`SupplementaryGroups=audio`), not to the account, so an update also repairs an older
  install. The unit exists three times and a test keeps the copies identical:
  `packaging/rpm/auris.service`, the `deb` job and `packaging/image/build-image.sh`.
  `install.sh` has its own unit and adds the account to the group instead.
- **Removal**:

| | Service | Data in `/var/lib/auris` | Account `auris` |
|---|---|---|---|
| `apt remove` | stopped, disabled | kept | kept |
| `apt purge` | stopped, disabled | deleted | deleted if its home is `/var/lib/auris` |
| `dnf remove` | stopped, disabled | kept, its place is printed | kept |
| `uninstall.sh` | stopped, disabled | kept | kept |
| `uninstall.sh --purge` | stopped, disabled | deleted | deleted if its home is `/var/lib/auris` |

An account with another home was there before Auris and may be someone's login: nothing
deletes it. Both sudoers files go with every removal.

## Self-update from the Settings UI (system installs) (#309)

Settings → System lets the user check, install and restart Auris in one click.
In a system install the program belongs to root, so the service (user `auris`)
cannot replace it: a root helper does. The `.deb`, the `.rpm`, `install.sh --system`
and the disk images install it, with nothing to do by hand (#984):

| File of the repository | Installed as | Mode |
|---|---|---|
| `packaging/auris-self-install` | `/usr/local/sbin/auris-self-install` | root, 755 |
| `packaging/auris-self-install.sudoers` | `/etc/sudoers.d/auris-self-install` | root, 440 |

It needs `sudo` and `curl`, which the packages recommend. The rule is there even when
`sudo` comes later. Removing the package, or running `uninstall.sh`, removes both files.

**0.9.1 and older do not have the helper**: update such a system install by hand once
(new `.deb` or `.rpm`, or `install.sh` again). The next updates work from the web page.

**Exact arguments are mandatory (#422)**: in the rule, `""` means no argument, and the
only other call allowed is `--restart`. Without them, the rule would accept any argument.
The helper answers any other one with exit code 64.

What happens during an update:

1. The updater downloads the archive, checks it, and puts it at a fixed path,
   `/var/lib/auris/update/auris-nightly.tar.gz` (the name is the same for a stable release).
2. It calls `sudo -n /usr/local/sbin/auris-self-install`. The helper copies the archive to
   a folder of root, because the service can change the first one at any time.
3. The helper downloads the official checksums over HTTPS and compares its copy with the
   latest stable release, then with the nightly. The service cannot tell it which one to
   expect. Any other archive is refused.
4. It installs that copy as `/usr/local/bin/auris` and keeps the previous program as
   `auris.old`.

"Restart Auris" runs `sudo -n /usr/local/sbin/auris-self-install --restart`. The restart
starts one second later from a systemd unit of its own: done by the helper itself, it
would stop the helper before Auris can answer.

`/etc/auris/update.conf`, a shell file of root, is optional. `TAG` accepts one release
only: `TAG=nightly`, or a version such as `TAG=v0.9.1`, which also refuses the later ones.
`TARGET` is the program to replace, `SERVICE` the unit to restart.

An install that can neither write the folder of its program nor use the helper refuses the
update before any download, and the notes of an available update start with what to do. This
is the case of a system install without `sudo`, and of Windows in `C:\Program Files`: run
the new `auris-setup-x64.exe` there. "Restart Auris" still works: Auris starts itself again.

### User installs (Linux) — part B of #422

Run without root, `install.sh` installs into the user's profile
(`~/.local/bin/auris`, `~/.local/share/auris`, `systemctl --user` unit) — see
[install.md](install.md). In this mode, **no helper and no sudoers rule are needed**:
the updater replaces the binary itself (re-exec, PID kept, `auris.old` backup then
cleanup), verifies the minisign signature (nightly channel, see below) and the
sha256 against `checksums-<triple>.txt` before installing
(rustls TLS, no bundled OpenSSL) and restores the backup on failure.


## Power control from the UI (system installs) (#771)

In the Power options modal, **Restart Auris** restarts only the Auris service/process (`/api/system/update/restart`), whereas **Restart device** (`/api/system/reboot`) and **Shut down device** (`/api/system/shutdown`) reboot or power off the host machine (requires `power_control = true` in `config.toml`, enabled by default).

When the systemd unit runs under `User=auris` (non-root), `systemctl reboot` / `systemctl poweroff` fails with `Access denied` unless explicitly allowed. Auris then falls back to `sudo -n systemctl reboot` / `sudo -n systemctl poweroff`. `install.sh --system`, the `.deb`/`.rpm` packages, and the disk images install this locked-down sudoers rule (exact arguments only):

```bash
sudo sh -c 'echo "auris ALL=(root) NOPASSWD: /usr/bin/systemctl reboot, /usr/bin/systemctl poweroff" > /etc/sudoers.d/auris-power'
sudo chmod 440 /etc/sudoers.d/auris-power
sudo visudo -c
```

Alternatively, on systems with `polkitd`, allow user `auris` to invoke `org.freedesktop.login1.reboot`, `org.freedesktop.login1.reboot-multiple-sessions`, `org.freedesktop.login1.power-off`, and `org.freedesktop.login1.power-off-multiple-sessions` via a rule in `/etc/polkit-1/rules.d/`.

## GPG signing (optional)

If the `GPG_PRIVATE_KEY` and `GPG_PASSPHRASE` secrets are set on the repository, the
`release` job signs each `.deb`/`.rpm` (`.asc`) at publication. Without the secret, the
packages are published unsigned; integrity is still ensured by `checksums.txt` / the `.sha256` files.

## Minisign signing of nightly archives (#530)

The `nightly` workflow signs each `auris-<triple>.tar.gz` with
[minisign](https://jedisct1.github.io/minisign/) and publishes
`auris-<triple>.tar.gz.minisig` next to it. On the nightly channel, the updater
downloads the `.minisig` and verifies it with the public key compiled into the
binary **before** writing anything to disk. A missing, altered or foreign
signature refuses the update; there is no sha256 fallback (the sha256 is still
checked as well). The trusted comment of the signature (`-t "file:<archive>"`)
names the archive: a valid signature whose `file:` field is not the downloaded
asset (the archive of another target) is refused. While the embedded key is empty, every nightly update is
refused and the nightly workflow publishes nothing.

### One-time setup (maintainer)

On your own machine, outside the repository (minisign >= 0.10):

```bash
minisign -G -p auris-minisign.pub -s auris-minisign.key   # asks for a password (or add -W for none)
gh secret set MINISIGN_SECRET_KEY --env release --repo mjcc30/auris < auris-minisign.key
gh secret set MINISIGN_PASSWORD --env release --repo mjcc30/auris  # only if the key has a password (prompted)
```

Then paste the **second line** of `auris-minisign.pub` (base64, starts with `RW`):

1. into `NIGHTLY_MINISIGN_PUBLIC_KEY` in `crates/auris-updater/src/verify.rs`
   (the only place the updater reads it; the nightly workflow checks each
   signature against it);
2. under *Public key* below, in this file and in `docs/fr/PACKAGING.md`.

Keep `auris-minisign.key` (and its password) in your password manager, never in
git, not even encrypted. Losing it means a new key pair and a release whose
updater carries the new public key.

### Public key

```
RWQbBSmAgk1uqhH697FZqTOM5ripvbfH2H1howZ81z0MJiWRi2ZlUgze
```

Manual check of a downloaded archive:

```bash
minisign -V -P <public key> -m auris-x86_64-unknown-linux-gnu.tar.gz
```

Limits: stable releases (`release.yml`) are not signed yet and keep the sha256
check only; the privileged helper of system installs re-verifies the sha256 of
the staged archive, whose signature the updater verified before staging it. The
signature carries no version: whoever can write to the `nightly` release can put
back an older signed archive (rollback); the version comparator of #530 is not
done yet.

## Local lint

```bash
python3 packaging/lint.py   # checks bash scripts, formula, manifest, spec, workflows, docs
```

The CI `packaging-lint` job runs this script on every push/PR.

## Docker, CasaOS & Yunohost

- **Docker image**: `docker.yml` builds and pushes `ghcr.io/mjcc30/auris`:
  - `v*.*.*` tag / published release → semver tags + **`latest`** (stable), only
    after the approval of the `release` environment and if the GitHub release exists
    (#985). Until then the images are only tagged `staging-vX.Y.Z-<arch>`. If the
    approval came too early, re-run the failed jobs once the release is published.
    Refuse or cancel the waiting run of an older version: approving it after a newer
    one moves `latest` and `X.Y` back;
  - push to `main` → **`edge`** (latest main) + `sha` tag, without approval.
  The sidebar shows the version and the commit of the running container (#192);
  the same commit, in full, is on the image:
  `docker inspect ghcr.io/mjcc30/auris:edge --format '{{index .Config.Labels "org.opencontainers.image.revision"}}'`.
  `.git` is not in the build context, so the commit comes from the `GIT_REV`
  build argument: `docker build --build-arg GIT_REV=$(git rev-parse HEAD) .`
  (without it the stamp reads `unknown`).
  **Updating a container** means pulling the new image and recreating it:
  `docker compose pull && docker compose up -d`. The image sets
  `AURIS_CONTAINER_IMAGE=1`, which refuses the in-place install (the new binary
  would be lost at the next recreation) and checks stable releases only, never
  the nightly channel; when a newer stable release exists, its notes start with
  this instruction.
  The `Dockerfile`
  is multi-stage (`node:22-bookworm-slim` builds the web interface from `ui/`,
  `rust:1-bookworm` embeds it → `debian:bookworm-slim`, `libasound2` +
  `ffmpeg` at runtime); the committed `ui/dist` is not used.
  `docker-compose.yml` (root) is the typical example (volume
  `./data:/data`, music in `:ro`, `devices: [/dev/snd]`, port 3000).
- **CasaOS**: `packaging/casaos/docker-compose.yml` is a custom CasaOS app
  (labels `x-casaos`: title/description/icon/port_map) that deploys the GHCR image.
- **Yunohost**: `packaging/yunohost/` is a schema v2 package that deploys the GitHub
  release binary (`/opt/auris`), with a systemd service on `127.0.0.1` and the
  Yunohost nginx reverse proxy (WebSocket). ⚠️ on every release:
  bump `version` and the amd64/arm64 `sha256` of `[resources.sources.main]` in
  `manifest.toml` (`curl -sL <asset-url> | sha256sum`).

## Disk images (manual build)

On a root Linux x86_64 host:

```bash
sudo apt install debootstrap parted kpartx qemu-user-static xz-utils
sudo ./packaging/image/build-image.sh pc  v0.9.2    # -> auris-pc-v0.9.2.img (+ .sha256)
sudo ./packaging/image/build-image.sh rpi v0.9.2    # -> auris-rpi-v0.9.2.img (+ .sha256)
```
