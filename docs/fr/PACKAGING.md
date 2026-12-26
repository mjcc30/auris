# Packaging & distribution

Auris est distribué sous plusieurs formes, toutes construites à partir des mêmes
binaires de release (assets `auris-<target>`) :

| Méthode | Fichier / emplacement | Construit par |
| --- | --- | --- |
| Script one-liner (RPi/Linux) | `install.sh` / `uninstall.sh` (racine) | — (télécharge la release) |
| Paquet `.deb` (amd64, arm64) | job `deb` de `.github/workflows/release.yml` | CI |
| Paquet `.rpm` (x86_64, aarch64) | `packaging/rpm/auris.spec` + job `rpm` | CI (`rpmbuild`) |
| Installeur Windows `.exe` (x64) | `packaging/windows/auris.iss` + `build-installer.ps1` : job `installer-win` (stable), jambe Windows de `nightly.yml` | CI (Inno Setup) |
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
2. `image.yml` construit les images disque. Seul un lancement manuel, avec la version, les
   attache à la release ; le lancement hebdomadaire les garde en artefacts du workflow.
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

## Installeur Windows dans la nightly (#1088)

La jambe Windows de `nightly.yml` lance `packaging/windows/build-installer.ps1`, le script
d'`installer-win` : il compile l'installeur, l'installe en silence sur le runner, vérifie le
programme installé et écrit `checksums-installer-win.txt`. S'il échoue, la jambe échoue et
aucune nightly n'est publiée. L'installeur n'est pas signé : minisign ne couvre que les
archives `.tar.gz` que lit l'updater.

L'installeur copie deux programmes (#1092). `auris.exe` est un programme de console. Les
raccourcis et le démarrage avec Windows utilisent `auris-launcher.exe`, qui lance `auris.exe`
sans fenêtre et affiche un message en cas d'échec : seul, il lance `auris start --open` ;
« Quitter Auris » lance `auris stop`. Le `.zip` contient les deux, le `.tar.gz` de l'updater
seulement `auris.exe` : gardez ces commandes, un ancien launcher s'en sert après une mise à
jour depuis la page web.

Le démarrage avec Windows est dans `HKLM`, pour tous les comptes : l'installeur tourne en
administrateur, dont le `HKCU` n'est pas toujours celui de la personne qui installe.
L'installeur et le désinstalleur lancent d'abord `auris stop`, puis terminent ce qui reste des
programmes installés. Une installation silencieuse ne relance pas Auris.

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

### Installations utilisateur (Linux) — partie B de #422

Lancé sans root, `install.sh` s'installe dans le profil de l'utilisateur
(`~/.local/bin/auris`, `~/.local/share/auris`, unité `systemctl --user`) — voir
[install.md](install.md). Dans ce mode, **aucun helper ni sudoers n'est requis** :
l'updater remplace le binaire lui-même (re-exec, PID conservé, backup `auris.old`
puis nettoyage), vérifie la signature minisign (canal nightly, voir plus bas) et le
sha256 contre `checksums-<triple>.txt` avant installation
(TLS rustls, aucun OpenSSL embarqué) et restaure le backup en cas d'échec. Le mode
`--system` (root) a besoin du helper verrouillé ci-dessus, que le script n'installe pas.
Ce helper lit les checksums de la release `nightly` sauf si `TAG` dit autre chose (#984).

## Alimentation depuis l'interface (installations système) (#771)

Dans la modale d'options d'alimentation, **Redémarrer Auris** relance uniquement le service/processus Auris (`/api/system/update/restart`), tandis que **Redémarrer l'appareil** (`/api/system/reboot`) et **Éteindre l'appareil** (`/api/system/shutdown`) redémarrent ou éteignent la machine hôte (nécessite `power_control = true` dans `config.toml`, actif par défaut).

Lorsque le service systemd tourne sous `User=auris` (non-root), `systemctl reboot` / `systemctl poweroff` échoue avec `Access denied` sans autorisation explicite. Auris tente alors `sudo -n systemctl reboot` / `sudo -n systemctl poweroff`. `install.sh --system`, les paquets `.deb`/`.rpm` et les images disque installent cette règle sudoers restreinte aux arguments exacts :

```bash
sudo sh -c 'echo "auris ALL=(root) NOPASSWD: /usr/bin/systemctl reboot, /usr/bin/systemctl poweroff" > /etc/sudoers.d/auris-power'
sudo chmod 440 /etc/sudoers.d/auris-power
sudo visudo -c
```

Alternative sur les systèmes équipés de `polkitd` : autoriser l'utilisateur `auris` sur `org.freedesktop.login1.reboot`, `org.freedesktop.login1.reboot-multiple-sessions`, `org.freedesktop.login1.power-off` et `org.freedesktop.login1.power-off-multiple-sessions` via `/etc/polkit-1/rules.d/`.

## Signature GPG (optionnel)

Si les secrets `GPG_PRIVATE_KEY` et `GPG_PASSPHRASE` sont définis sur le dépôt, le job
`release` signe chaque `.deb`/`.rpm` (`.asc`) à la publication. Sans secret, les paquets
sont publiés non signés ; l'intégrité reste assurée par `checksums.txt` / les `.sha256`.

## Signature minisign des archives nightly (#530)

Le workflow `nightly` signe chaque `auris-<triple>.tar.gz` avec
[minisign](https://jedisct1.github.io/minisign/) et publie
`auris-<triple>.tar.gz.minisig` à côté. Sur le canal nightly, l'updater télécharge
le `.minisig` et le vérifie avec la clé publique compilée dans le binaire **avant**
d'écrire quoi que ce soit sur le disque. Une signature absente, altérée ou d'une
autre clé refuse la mise à jour ; aucun repli sur le sha256 (qui reste vérifié en
plus). Le commentaire de confiance de la signature (`-t "file:<archive>"`) nomme
l'archive : une signature valide dont le champ `file:` n'est pas l'asset téléchargé
(l'archive d'une autre cible) est refusée. Tant que la clé embarquée est vide, toute mise à jour nightly est refusée et
le workflow nightly ne publie rien.

### Mise en place (une fois, mainteneur)

Sur votre machine, hors du dépôt (minisign >= 0.10) :

```bash
minisign -G -p auris-minisign.pub -s auris-minisign.key   # demande un mot de passe (ou -W pour aucun)
gh secret set MINISIGN_SECRET_KEY --env release --repo mjcc30/auris < auris-minisign.key
gh secret set MINISIGN_PASSWORD --env release --repo mjcc30/auris  # seulement si la clé a un mot de passe (demandé)
```

Collez ensuite la **deuxième ligne** de `auris-minisign.pub` (base64, commence par `RW`) :

1. dans `NIGHTLY_MINISIGN_PUBLIC_KEY` de `crates/auris-updater/src/verify.rs`
   (le seul endroit où l'updater la lit ; le workflow nightly y vérifie chaque
   signature) ;
2. sous *Clé publique* ci-dessous, dans ce fichier et dans `docs/en/PACKAGING.md`.

Gardez `auris-minisign.key` (et son mot de passe) dans votre gestionnaire de mots de
passe, jamais dans git, même chiffrée. La perdre impose une nouvelle paire et une
release dont l'updater embarque la nouvelle clé publique.

### Clé publique

```
RWQbBSmAgk1uqhH697FZqTOM5ripvbfH2H1howZ81z0MJiWRi2ZlUgze
```

Vérification manuelle d'une archive téléchargée :

```bash
minisign -V -P <clé publique> -m auris-x86_64-unknown-linux-gnu.tar.gz
```

Limites : les releases stables (`release.yml`) ne sont pas encore signées et gardent
la seule vérification sha256 ; le helper privilégié des installations système
revérifie le sha256 de l'archive stagée, dont l'updater a vérifié la signature avant
de la stager. La signature ne porte pas de version : quelqu'un qui peut écrire dans
la release `nightly` peut y remettre une ancienne archive signée (retour arrière) ;
le comparateur de versions de #530 n'est pas encore fait.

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
sudo ./packaging/image/build-image.sh pc  v0.9.0    # -> auris-pc-v0.9.0.img (+ .sha256)
sudo ./packaging/image/build-image.sh rpi v0.9.0    # -> auris-rpi-v0.9.0.img (+ .sha256)
```
