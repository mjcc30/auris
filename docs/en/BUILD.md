# Building from source

This guide explains how to **build Auris reproducibly** from source — whether you
want to contribute, package it, or containerize it. All paths produce the same
`auris` binary from the same pinned `Cargo.lock`.

## Prerequisites

| Tool | Why | Version |
|---|---|---|
| Rust (via rustup) | builds the Cargo workspace | 1.100.1 pinned (`rust-toolchain.toml`), MSRV >= 1.89 (`rust-version`), edition 2024 |
| C compiler (gcc, clang or MSVC) | `ring` and the bundled SQLite; for a cross build, the one of the target | — |
| Node.js + npm | builds the UI (`ui/`) | recent LTS |
| Python 3 | repo tooling (`tools/*.py`, i18n audit) | ≥ 3.10 |
| ALSA dev (`libasound2-dev`), OpenSSL dev, pkg-config | native deps on Linux | — |
| (optional) Docker | reproducible container build | ≥ 24 |
| (optional) Nix | reproducible build via flake | with flakes enabled |

On Windows: Git Bash + rustup (target `x86_64-pc-windows-msvc`, MSVC required).
  In a fresh PowerShell, `cargo` may be missing (`CommandNotFoundException`):
  rustup installs to `%USERPROFILE%\.cargoin` but a new session does not
  always pick it up. Fix for the current session:
  `$env:Path += ";$env:USERPROFILE\.cargoin"`
  Permanent (new shells): `[Environment]::SetEnvironmentVariable("Path", $env:Path + ";$env:USERPROFILE\.cargoin", "User")`
  Or skip the host toolchain entirely and use Docker (section below).
On macOS: `xcode-select --install` + rustup.

## 1. Local build (development)

```bash
git clone https://github.com/mjcc30/auris.git && cd auris

# Embedded UI: build it before cargo. The committed ui/dist is an old snapshot,
# so without this step the binary embeds an outdated interface.
cd ui && npm ci && npm run build && cd ..

# Debug binary (fast, verbose logs)
cargo build -p auris
./target/debug/auris serve --port 3000 --data-dir /tmp/auris

# Release binary (what install.sh serves)
cargo build --release -p auris
./target/release/auris serve --port 3000
```

Checks before committing (see AGENTS.md): `cargo fmt`, `cargo clippy --workspace
--all-targets -D warnings`, `cargo test --workspace`, `cd ui && npx tsc --noEmit &&
npm test`, `python3 tools/i18n-audit.py`, Playwright e2e if the UI changed.

## 2. Multi-target release build (as CI does)

Official targets (`.github/workflows/release.yml`):

```bash
rustup target add x86_64-unknown-linux-gnu aarch64-unknown-linux-gnu \
                  aarch64-apple-darwin x86_64-pc-windows-msvc
cargo build --release --target x86_64-unknown-linux-gnu -p auris
# etc. — CI cross-compiles with the installed targets + 7z for Windows
```

## 3. Reproducible build via Nix

```bash
nix build ./packaging/nix#auris        # Linux x86_64/aarch64, macOS arm64 binary
```

The flake (`packaging/nix/flake.nix`) pins nixpkgs and asset hashes; the `nix`
CI job validates the build on every PR.

## 4. Reproducible build via Docker

```bash
# local image (multi-stage: node:22 UI + rust:1-bookworm -> debian:bookworm-slim)
# GIT_REV is embedded as an OCI label: you always know which commit you are testing
docker build --build-arg GIT_REV=$(git rev-parse HEAD) -t auris:local .

# run: UI on :3000, persistent data, music read-only
docker rm -f auris
docker run -d --name auris -p 3000:3000 \
  -v auris-data:/data -v /path/to/music:/music:ro \
  --device /dev/snd auris:local

# check the commit embedded in the image (or in the running container)
docker inspect auris:local --format '{{index .Config.Labels "org.opencontainers.image.revision"}}'

# or via compose (docker-compose.yml at the repo root)
mkdir -p data music && docker compose up -d
```

The official image is published to **GHCR** by `.github/workflows/docker.yml` (amd64 + arm64):

| Tag | When ? | Use |
| --- | --- | --- |
| `latest` (and `vX.Y.Z`, `vX.Y`) | every release / `v*.*.*` tag | production, stable |
| `edge` (+ `sha` tag) | every push to `main` | try the latest fixes before a release |
| `auris:local` | manual `docker build .` | reproducible build from source |

To check the commit embedded in an image (local build with `GIT_REV`, or CI image
which receives `${{ github.sha }}`):
`docker inspect <image> --format '{{index .Config.Labels "org.opencontainers.image.revision"}}'`
— compare with `git rev-parse HEAD`. Local rebuilds are sped up by BuildKit caches
(cargo registry and git).
Notes: the image builds the web interface from `ui/` in a Node stage (the committed
`ui/dist` is not used, no Node is needed on the host); `/dev/snd` gives
access to the host DAC (bit-perfect ALSA) and is optional; `AURIS_AUTO_UPDATE=false`
in the container (updates happen by recreating the container from the new image).

## 5. Reproducibility: what is pinned

- `Cargo.lock` committed → same Rust dependency versions;
- `ui/package-lock.json` committed → same npm versions (`npm ci`);
- the binary embeds a `git commit + build date` stamp (`auris version`);
- Docker/Nix start from the same sources + locks → same artifacts.

## 6. Bundle budget — first screen (#177)

Budget: **< 250 kB gzip total** for the first screen (initial JS + CSS
referenced by `dist/index.html`). Measured after `npm run build`:

```bash
python3 tools/bundle-budget.py --dir ui/dist
```

The script fails (exit 1) above the budget; it runs in CI (GitHub `ui` job
and the GitLab mirror `ui` job). Current: index JS 224 kB (71 kB gzip) +
CSS 40 kB (8 kB gzip) ≈ **79 kB gzip**.

How it stays small:

- views are **lazy chunks** (`React.lazy` in `ui/src/App.tsx`): the first
  screen loads only the app shell + the active view (Settings 61 kB,
  Library 20 kB, Sources 17 kB… are separate chunks);
- locale packs (`/locales/*.json`) are fetched at runtime from
  `/api/packs/locale/{lang}.json`, never bundled in the JS;
- while playing, the likely next views (queue, sources, playlists, radios)
  are prefetched 3 s after playback starts, so navigation feels instant.

## See also

- [Packaging & distribution](PACKAGING.md) (deb/rpm/winget/brew/flatpak/yunohost/CasaOS/disk images)
- [Install](install.md)
- [API](API.md)
