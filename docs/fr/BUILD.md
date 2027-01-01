# Build depuis les sources

Ce guide explique comment **construire Auris de façon reproductible** depuis les
sources, que ce soit pour contribuer, packager, ou conteneuriser. Toutes les voies
produisent le même binaire `auris` à partir du même `Cargo.lock` épinglé.

## Prérequis

| Outil | Pourquoi | Version |
|---|---|---|
| Rust (via rustup) | compilation du workspace Cargo | 1.100.1 épinglé (`rust-toolchain.toml`), MSRV >= 1.89 (`rust-version`), édition 2024 |
| Compilateur C (gcc, clang ou MSVC) | `ring` et le SQLite inclus ; pour une compilation croisée, celui de la cible | — |
| Node.js + npm | build de l'UI (`ui/`) | LTS récent |
| Python 3 | outils du dépôt (`tools/*.py`, audit i18n) | ≥ 3.10 |
| ALSA dev (`libasound2-dev`), OpenSSL dev, pkg-config | dépendances natives Linux | — |
| (optionnel) Docker | build conteneurisé reproductible | ≥ 24 |
| (optionnel) Nix | build reproductible via flake | avec flakes activés |

Sous Windows : Git Bash + rustup (cible `x86_64-pc-windows-msvc`, MSVC requis).
  Dans un PowerShell frais, `cargo` peut manquer (`CommandNotFoundException`) :
  rustup s'installe dans `%USERPROFILE%\.cargoin` mais une nouvelle session
  ne l'a pas toujours dans le PATH. Correctif pour la session courante :
  `$env:Path += ";$env:USERPROFILE\.cargoin"`
  Permanent (nouveaux shells) : `[Environment]::SetEnvironmentVariable("Path", $env:Path + ";$env:USERPROFILE\.cargoin", "User")`
  Ou sauter la toolchain host et utiliser Docker (section ci-dessous).
Sous macOS : `xcode-select --install` + rustup.

## 1. Build local (développement)

```bash
git clone https://github.com/mjcc30/auris.git && cd auris

# UI embarquée (ui/dist est commité, mais rebuild nécessaire après modif de ui/src)
cd ui && npm ci && npm run build && cd ..

# Binaire debug (rapide, avec logs verbeux)
cargo build -p auris
./target/debug/auris serve --port 3000 --data-dir /tmp/auris

# Binaire release (ce que sert install.sh)
cargo build --release -p auris
./target/release/auris serve --port 3000
```

Vérifications avant commit (voir AGENTS.md) : `cargo fmt`, `cargo clippy --workspace
--all-targets -D warnings`, `cargo test --workspace`, `cd ui && npx tsc --noEmit &&
npm test`, `python3 tools/i18n-audit.py`, e2e Playwright si UI modifiée.

## 2. Build release multi-cibles (comme la CI)

Les cibles officielles (`.github/workflows/release.yml`) :

```bash
rustup target add x86_64-unknown-linux-gnu aarch64-unknown-linux-gnu \
                  aarch64-apple-darwin x86_64-pc-windows-msvc
cargo build --release --target x86_64-unknown-linux-gnu -p auris
# etc. — la CI cross-compile via les cibles installées + 7z pour Windows
```

## 3. Build reproductible via Nix

```bash
nix build ./packaging/nix#auris        # binaire Linux x86_64/aarch64, macOS arm64
```

Le flake (`packaging/nix/flake.nix`) épingle nixpkgs et les hashs des assets ;
le job `nix` de la CI valide le build à chaque PR.

## 4. Build reproductible via Docker

```bash
# image locale (multi-stage : rust:1-bookworm -> debian:bookworm-slim)
# GIT_REV est embarqué comme label OCI : on sait toujours quel commit on teste
docker build --build-arg GIT_REV=$(git rev-parse HEAD) -t auris:local .

# run : UI sur :3000, données persistées, musique en lecture seule
docker rm -f auris
docker run -d --name auris -p 3000:3000 \
  -v auris-data:/data -v /chemin/musique:/music:ro \
  --device /dev/snd auris:local

# vérifier le commit embarqué dans l'image (ou dans le conteneur lancé)
docker inspect auris:local --format '{{index .Config.Labels "org.opencontainers.image.revision"}}'

# ou via compose (docker-compose.yml à la racine)
mkdir -p data music && docker compose up -d
```

L'image officielle est publiée sur **GHCR** par `.github/workflows/docker.yml` (amd64 + arm64) :

| Tag | Quand ? | Usage |
| --- | --- | --- |
| `latest` (et `vX.Y.Z`, `vX.Y`) | chaque release / tag `v*.*.*` | production, stable |
| `edge` (+ tag `sha`) | chaque push sur `main` | tester les derniers correctifs avant release |
| `auris:local` | `docker build .` manuel | build reproductible depuis les sources |

Pour vérifier le commit embarqué dans une image (build local avec `GIT_REV`, ou image
CI qui reçoit `${{ github.sha }}`) :
`docker inspect <image> --format '{{index .Config.Labels "org.opencontainers.image.revision"}}'`
— à comparer avec `git rev-parse HEAD`. Les rebuilds locaux sont accélérés par les
caches BuildKit (`/usr/local/cargo/registry`, `/usr/local/cargo/git`).
Notes : `ui/dist` est commité donc le build Docker n'a pas besoin de Node ;
`/dev/snd` sert au DAC hôte (lecture bit-perfect ALSA), facultatif ;
`AURIS_AUTO_UPDATE=false` dans le conteneur (les mises à jour se font en
recréant le conteneur depuis la nouvelle image).

## 5. Reproductibilité : ce qui est épinglé

- `Cargo.lock` commité → mêmes versions de dépendances Rust ;
- `ui/package-lock.json` commité → mêmes versions npm (`npm ci`) ;
- binaire embarque un tampon `commit git + date de build` (`auris version`) ;
- Docker/Nix partent des mêmes sources + locks → mêmes artefacts.

## 6. Budget de bundle — premier écran (#177)

Budget : **< 250 ko gzip au total** pour le premier écran (JS + CSS initial
référencés par `dist/index.html`). Mesuré après `npm run build` :

```bash
python3 tools/bundle-budget.py --dir ui/dist
```

Le script échoue (exit 1) au-dessus du budget ; il tourne en CI (job `ui`
GitHub et job `ui` du miroir GitLab). Actuellement : JS index 224 ko
(71 ko gzip) + CSS 40 ko (8 ko gzip) ≈ **79 ko gzip**.

Pourquoi ça reste petit :

- les vues sont des **chunks lazy** (`React.lazy` dans `ui/src/App.tsx`) :
  le premier écran ne charge que la coquille + la vue active (Settings
  61 ko, Library 20 ko, Sources 17 ko… sont des chunks séparés) ;
- les packs de langue (`/locales/*.json`) sont récupérés à l'exécution via
  `/api/packs/locale/{lang}.json`, jamais embarqués dans le JS ;
- pendant la lecture, les vues probables suivantes (file d'attente,
  sources, playlists, radios) sont préfetchées 3 s après le début de la
  lecture : la navigation paraît instantanée.

## Voir aussi

- [Packaging & distribution](PACKAGING.md) (deb/rpm/winget/brew/flatpak/yunohost/CasaOS/images disque)
- [Installer](install.md)
- [API](API.md)
