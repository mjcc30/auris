# Packaging & distribution

Auris est distribué sous plusieurs formes, toutes construites à partir des mêmes
binaires de release (assets `auris-<target>`) :

| Méthode | Fichier / emplacement | Construit par |
| --- | --- | --- |
| Script one-liner (RPi/Linux/macOS) | `install.sh` / `uninstall.sh` (racine) | — (télécharge la release) |
| Paquet `.deb` (amd64, arm64) | job `deb` de `.github/workflows/release.yml` | CI |
| Paquet `.rpm` (x86_64, aarch64) | `packaging/rpm/auris.spec` + job `rpm` | CI (`rpmbuild`) |
| Installeur Windows `.exe` (x64) | `packaging/windows/auris.iss` + job `installer-win` | CI (Inno Setup) |
| Formule Homebrew (macOS arm64) | `packaging/brew/auris.rb` | manuel / tap `mjcc30/homebrew-auris` |
| Manifeste winget (Windows x64) | `packaging/winget/mjcc30.Auris.yaml` | PR vers `microsoft/winget-pkgs` |
| Bundle Flatpak (x86_64) | `packaging/flatpak/audio.auris.Auris.yml` + job `flatpak` | CI (`flatpak-builder`) ; Flathub via PR dédié |
| Paquet Nix (linux x86_64/aarch64, darwin arm64) | `packaging/nix/flake.nix` | validé en CI (job `nix`), build côté client |
| Image Docker (amd64, arm64) → GHCR | `Dockerfile` + `docker-compose.yml` + workflow `.github/workflows/docker.yml` | CI (`docker.yml`) : tag `v*`/release → `latest` ; push `main` → `edge` |
| App CasaOS (custom) | `packaging/casaos/docker-compose.yml` | — (déploie l'image GHCR) |
| Package Yunohost (schéma v2) | `packaging/yunohost/` (manifest + scripts + conf nginx) | manuel (binaire de release) |
| Images disque (PC x86_64, RPi arm64) | `packaging/image/build-image.sh` | workflow `.github/workflows/image.yml` |

## Cycle de release

1. Pousser un tag `vX.Y.Z` → `release.yml` build les binaires (Linux gnu x86_64/aarch64,
   macOS arm64, Windows x64), les paquets `.deb`/`.rpm`, et `checksums.txt` ;
   `docker.yml` publie en parallèle l'image `ghcr.io/mjcc30/auris` (amd64 + arm64).
2. `image.yml` (manuel ou hebdo) construit les images disque et les attache à la release.
3. Mettre à jour les gestionnaires de paquets externes :

```bash
python3 packaging/brew/update-formula.py vX.Y.Z     # met à jour version/url/sha256 de la formule
python3 packaging/winget/update-manifest.py vX.Y.Z  # idem pour le manifeste winget
python3 packaging/rpm/update-spec.py vX.Y.Z         # idem pour le spec RPM (utilisé aussi en CI)
python3 packaging/windows/update-iss.py vX.Y.Z      # idem pour l'installeur Inno Setup
python3 packaging/flatpak/update-flatpak.py vX.Y.Z  # idem pour le manifeste flatpak-builder
python3 packaging/nix/update-nix.py vX.Y.Z          # idem pour le flake Nix (3 assets)
```

1. Ouvrir les PR externes :
   - Homebrew : `gh repo create mjcc30/homebrew-auris --public` (une fois), puis copier
     `packaging/brew/auris.rb` dans `Formula/auris.rb` du tap.
   - winget : PR sur `microsoft/winget-pkgs`, branche `mjcc30.Auris-<version>`, fichier dans
     `manifests/m/mjcc30/Auris/<version>/mjcc30.Auris.yaml`, validé avec `winget validate`.

## Mise à jour depuis l'interface (installations système) (#309)

Réglages → Système permet de vérifier, installer et redémarrer Auris en un clic.
Quand le binaire appartient à root (install `.deb`/`.rpm`/manuelle dans
`/usr/local/bin`), l'utilisateur du service ne peut pas le remplacer directement :
installer une fois l'helper privilégié :

```bash
sudo install -m 755 packaging/auris-self-install /usr/local/sbin/auris-self-install
sudo sh -c 'echo "auris ALL=(root) NOPASSWD: /usr/local/sbin/auris-self-install \"\", /usr/local/sbin/auris-self-install --restart" > /etc/sudoers.d/auris-self-install'
sudo chmod 440 /etc/sudoers.d/auris-self-install
sudo visudo -c   # valide la syntaxe sudoers
```

**Arguments exacts obligatoires (#422)** : `""` = aucun argument, plus `--restart`.
Sans ces args exacts, la règle autorise le user `auris` à passer n'importe quels
arguments au helper — et l'ancienne version du helper copiait `$1` vers `$2` en
root sans vérification (privesc root triviale pour tout process compromis sous
`auris`).

Avec cette règle verrouillée, l'updater stage l'archive téléchargée à chemin fixe
(`/var/lib/auris/update/auris-nightly.tar.gz`) puis appelle
`sudo -n /usr/local/sbin/auris-self-install` **sans argument** : le helper
re-télécharge les checksums officiels de la release en HTTPS, vérifie le sha256 de
l'archive stagée, refuse en cas d'écart, puis installe vers la cible fixe
(`/usr/local/bin/auris` par défaut ; surchargeable via `/etc/auris/update.conf`,
fichier root-owned) en conservant un backup `.old`. « Redémarrer Auris » exécute
`sudo -n /usr/local/sbin/auris-self-install --restart`. Tout autre argument est
refusé (exit 64). Sans l'helper, les installs utilisateur gardent l'auto-mise à
jour directe, et un check en échec s'affiche comme un message clair (jamais
« vundefined »).

### Installations utilisateur (par défaut, multi-plateformes) — partie B de #422

Par défaut, `install.sh` s'installe **sans root** dans le profil de l'utilisateur
(`~/.local/bin/auris`, `~/.local/share/auris`, unité `systemctl --user` ; Windows :
`%USERPROFILE%` + tâche planifiée utilisateur ; macOS : LaunchAgent) — voir
[install.md](install.md). Dans ce mode, **aucun helper ni sudoers n'est requis** :
l'updater remplace le binaire lui-même (re-exec, PID conservé, backup `auris.old`
puis nettoyage), vérifie le sha256 contre `checksums-<triple>.txt` avant installation
(TLS rustls, aucun OpenSSL embarqué) et restaure le backup en cas d'échec. Le mode
`--system` (root) reste disponible et utilise le helper verrouillé ci-dessus.

## Signature GPG (optionnel)

Si les secrets `GPG_PRIVATE_KEY` et `GPG_PASSPHRASE` sont définis sur le dépôt, le job
`release` signe chaque `.deb`/`.rpm` (`.asc`) à la publication. Sans secret, les paquets
sont publiés non signés ; l'intégrité reste assurée par `checksums.txt` / les `.sha256`.

## Lint local

```bash
python3 packaging/lint.py   # vérifie scripts bash, formule, manifeste, spec, workflows, docs
```

Le job `packaging-lint` de la CI exécute ce script à chaque push/PR.

## Docker, CasaOS & Yunohost

- **Image Docker** : `docker.yml` build et pousse `ghcr.io/mjcc30/auris` :
  - tag `v*.*.*` / release publiée → tags semver + **`latest`** (stable) ;
  - push sur `main` → **`edge`** (dernier main) + tag `sha`.
  Pour savoir quel commit tourne dans un conteneur :
  `docker inspect ghcr.io/mjcc30/auris:edge --format '{{index .Config.Labels "org.opencontainers.image.revision"}}'`
  (la sidebar affiche aussi `v<version> · <commit>`, #192).
  Le `Dockerfile`
  est multi-stage (`rust:1-bookworm` → `debian:bookworm-slim`, `libasound2` +
  `ffmpeg` en runtime) ; l'UI `ui/dist` étant commitée, aucun Node n'est requis
  dans le build. `docker-compose.yml` (racine) est l'exemple type (volume
  `./data:/data`, musique en `:ro`, `devices: [/dev/snd]`, port 3000).
- **CasaOS** : `packaging/casaos/docker-compose.yml` est une app custom CasaOS
  (labels `x-casaos` : titre/description/icône/port_map) qui déploie l'image GHCR.
- **Yunohost** : `packaging/yunohost/` est un package schéma v2 qui déploie le
  binaire de la release GitHub (`/opt/auris`), avec service systemd en
  `127.0.0.1` et reverse proxy nginx Yunohost (WebSocket). ⚠️ à chaque release :
  bump `version` et les `sha256` amd64/arm64 de `[resources.sources.main]` dans
  `manifest.toml` (`curl -sL <url-asset> | sha256sum`).

## Images disque (build manuel)

Sur un hôte Linux x86_64 en root :

```bash
sudo apt install debootstrap parted kpartx qemu-user-static xz-utils
sudo ./packaging/image/build-image.sh pc  v0.8.0    # -> auris-pc-v0.8.0.img (+ .sha256)
sudo ./packaging/image/build-image.sh rpi v0.8.0    # -> auris-rpi-v0.8.0.img (+ .sha256)
```
