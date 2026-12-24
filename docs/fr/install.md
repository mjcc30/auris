# Installer Auris

> **Canal de release (#285) :** les paquets stables (.deb/.rpm/.flatpak/installeur) sont publiés à partir de la v0.9.1. `install.sh` installe la dernière version stable. Il installe la prerelease roulante **`nightly`**, rebuild chaque nuit depuis `main`, avec `--nightly` ou tant qu'aucune version stable n'existe.

## Installation utilisateur (par défaut, sans root) — multi-plateforme

Depuis la partie B de #422, `install.sh` s'installe **sans privilège administrateur**
dans le profil de l'utilisateur courant, et la mise à jour nightly se fait **sans
`sudo`** : le binaire se remplace lui-même (le noyau remplace le processus en cours,
le PID est conservé) puis efface l'ancien binaire `auris.old`. Plus besoin du helper
`auris-self-install` ni de la règle sudoers (réservés au mode `--system`).

```bash
curl -fsSL https://raw.githubusercontent.com/mjcc30/auris/main/install.sh | bash
# mode system historique (root, /usr/local/bin, service system) :
curl -fsSL https://raw.githubusercontent.com/mjcc30/auris/main/install.sh | sudo bash -s -- --system
```

| Plateforme | Binaire | Données | Service auto | Mise à jour |
|---|---|---|---|---|
| Linux (x86_64/aarch64) | `~/.local/bin/auris` | `~/.local/share/auris` | `systemctl --user` (unité `~/.config/systemd/user/auris.service`, linger conseillé en headless) | auto, sans sudo |
| Windows 10/11 | `%USERPROFILE%\.local\bin\auris.exe` | `%APPDATA%\Auris` | tâche planifiée utilisateur au login | auto, sans admin |
| macOS (arm64) | `~/.local/bin/auris` (ou `~/Applications`) | `~/Library/Application Support/Auris` | LaunchAgent `~/Library/LaunchAgents/audio.auris.auris.plist` | auto, sans admin |

Désinstallation : `bash uninstall.sh --user` (ou `--system` / `--purge` selon le mode
d'installation). Les mises à jour vérifient la somme SHA-256 du binaire téléchargé contre
le fichier `checksums-<triple>.txt` officiel avant toute installation, et restaurent
l'ancien binaire (`auris.old`) en cas d'échec.

## Premier lancement — 3 étapes (tutoriel)

Quelle que soit la méthode d'installation, le premier lancement est le même.
Chaque étape montre **ce qu'il faut faire** et **ce que vous devez voir**.

### Étape 1 — ajouter une source

Interface web → **Sources** → bouton **« Ajouter une source »** : une modale
s'ouvre avec un onglet par type de source (dossier local, USB, NAS SMB/CIFS,
radio, YouTube…).

![Modale d'ajout de source](../assets/screenshot-sources-add-modal.png)

Remplissez l'onglet correspondant à votre installation (IP du NAS + partage +
identifiants, ou chemin local), puis cliquez sur **Ajouter la source**. La
source apparaît dans la barre latérale sous **Vos sources** avec une pastille
de santé (verte = joignable).

![Vue Sources](../assets/screenshot-sources.png)

### Étape 2 — scanner

Dans la vue **Sources**, appuyez sur **« Scanner la source »**. La bibliothèque
se remplit en arrière-plan — une bibliothèque vide au premier lancement est
normale, ce sont les étapes 1 et 2 qui y remédient.

### Étape 3 — écouter

Ouvrez **Parcourir**, cliquez sur votre source, choisissez un album ou un
morceau, appuyez sur lecture (ou **« Tout lire »**). La barre de lecture en bas
affiche le morceau en cours, le vrai badge de format (ex. `FLAC · 44.1K · 16B ·
2CH`) et le chemin du signal.

![Parcourir une source](../assets/screenshot-browse.png)

Première lecture, enregistrée de bout en bout (données de démo) :

<video controls muted playsinline width="100%">
  <source src="../assets/video-first-play.mp4" type="video/mp4">
  <source src="../assets/video-first-play.webm" type="video/webm">
</video>

## Docker (recommandé pour un serveur / NAS)

Image officielle multi-arch (amd64 + arm64) sur GHCR :

```bash
docker run -d --name auris -p 3000:3000 \
  -v auris-data:/data -v /chemin/vers/ma/musique:/music:ro \
  --device /dev/snd \
  ghcr.io/mjcc30/auris:latest
# puis ouvrir http://<hote>:3000
```

Ou avec l'exemple fourni à la racine du dépôt :

```bash
git clone https://github.com/mjcc30/auris.git && cd auris
mkdir -p data music   # music = votre bibliothèque
$EDITOR docker-compose.yml   # ajustez le chemin ./music
 docker compose up -d
```

- `data` : persistance (bibliothèque indexée, playlists, réglages, partages).
- `music` : bibliothèque musicale montée en lecture seule — à déclarer comme
  source « local » dans l'UI (chemin `/music` dans le conteneur).
- `/dev/snd` : accès au DAC de l'hôte pour la lecture bit-perfect (ALSA).
  Sans ce device, retirez l'option : Auris pilote alors d'autres sorties
  (DLNA, navigateur, multiroom).

### CasaOS

App custom prête à l'emploi : `packaging/casaos/docker-compose.yml`.
CasaOS → Apps → Custom App → coller le compose (les labels `x-casaos` remplissent
titre, description, icône et port_map automatiquement), puis ouvrir
`http://<ip-casaos>:3000`. Voir `packaging/casaos/README.md`.

### Umbrel

App Umbrel App Store prête à soumettre : `packaging/umbrel/`
(`umbrel-app.yml` + `docker-compose.yml` + `icon.svg`, voir
`packaging/umbrel/README.md`). En attendant la validation du store, test local :

```bash
APP_PORT=3000 APP_DATA_DIR=$PWD/.umbrel-test   docker compose -f packaging/umbrel/docker-compose.yml up
# puis ouvrir http://localhost:3000
```

### Yunohost

Package Yunohost (schéma v2) dans `packaging/yunohost/` : le binaire de la
release est déployé dans `/opt/auris`, servi par systemd en `127.0.0.1` et
exposé par le nginx de Yunohost (WebSocket inclus pour le temps réel de l'UI).

```bash
sudo yunohost app install https://github.com/mjcc30/auris.git \
  --args "domain=exemple.tld&path=/auris&is_public=false&admin=$USER"
# puis ouvrir https://exemple.tld/auris
```

Voir `packaging/yunohost/README.md` (mise à jour des sha256 à chaque release).

## Raspberry Pi (clé en main)

```bash
curl -fsSL https://raw.githubusercontent.com/mjcc30/auris/main/install.sh | sudo bash -s -- --system
# puis : http://raspberrypi.local:3000
```

Le script installe le dernier build **`nightly`** (binaire `aarch64`) dans `/usr/local/bin/auris`, crée
l'utilisateur `auris`, le data-dir `/var/lib/auris` et l'unité systemd
`auris.service` (démarrage auto au boot). Désinstallation : `sudo bash uninstall.sh --system`.

## Paquet .deb (Debian / Ubuntu / Raspberry Pi OS)

```bash
V=v1.0.0   # paquets stables (.deb/.rpm/.flatpak/images) publiés depuis v1.0.0 (#285) — d'ici là : install.sh ou les binaires nightly
curl -fsSLO "https://github.com/mjcc30/auris/releases/download/$V/auris_${V#v}-1_amd64.deb"   # ou _arm64.deb
sudo apt install ./auris_*-1_amd64.deb
# le service auris.service est activé et démarré automatiquement
```

Vérifiez l'intégrité avec le fichier `.sha256` publié à côté du paquet.
Suppression : `sudo apt purge auris`.

## Paquet .rpm (Fedora / RHEL / openSUSE)

```bash
V=v1.0.0
curl -fsSLO "https://github.com/mjcc30/auris/releases/download/$V/auris-${V#v}-1.x86_64.rpm"  # ou .aarch64.rpm
sudo dnf install ./auris-*-1.x86_64.rpm
```

## Homebrew (macOS Apple Silicon)

```bash
brew tap mjcc30/auris
brew install auris
brew services start auris    # service launchd, http://localhost:3000
```

## winget (Windows 10/11)

```powershell
winget install mjcc30.Auris
auris serve --port 3000    # ou via le menu Démarrer
```

## Installeur Windows (.exe, Inno Setup)

Téléchargez `auris-setup-x64.exe` dans les [releases](https://github.com/mjcc30/auris/releases)
(vérifiez avec le `.sha256` voisin) et lancez-le : il installe Auris dans
`C:\Program Files\Auris`, crée les raccourcis et peut démarrer Auris au login
(interface web http://localhost:3000).

## Flatpak (Linux x86_64)

```bash
# bundle signé de la release :
curl -fsSLO https://github.com/mjcc30/auris/releases/download/v1.0.0/auris.flatpak
flatpak install --user auris.flatpak
flatpak run audio.auris.Auris serve --port 3000
# ou via Flathub quand le paquet y sera soumis : flatpak install flathub audio.auris.Auris
```

## Nix (Linux x86_64/aarch64, macOS arm64)

```bash
nix run 'github:mjcc30/auris/nix-nightly?dir=packaging/nix#auris' -- serve --port 3000
# ou : nix profile install 'github:mjcc30/auris/nix-nightly?dir=packaging/nix#auris'
```

Le flake empaquette le binaire de la release correspondant à votre plateforme
(`packaging/nix/flake.nix`, validé en CI par `nix build`). Avant la v1.0.0 le
seul canal publié est `nightly`, dont le binaire change à chaque build : le job
nightly ré-épingle ses hashs sur la branche roulante `nix-nightly`, installez
depuis cette branche plutôt que depuis `main`.

## Image disque prête à flasher

Depuis les [releases](https://github.com/mjcc30/auris/releases), téléchargez :

- `auris-pc-vX.Y.Z.img.xz` — PC x86_64 (Debian stable embarquée, bootable BIOS/UEFI)
- `auris-rpi-vX.Y.Z.img.xz` — Raspberry Pi 4/5 (Raspberry Pi OS Lite arm64, ssh actif au premier boot)

```bash
xz -dkc auris-rpi-vX.Y.Z.img.xz | sudo dd of=/dev/sdX bs=4M status=progress conv=fsync
# ou flashez directement le .img avec Raspberry Pi Imager
```

## Binaires seuls (Linux / macOS / Windows)

Téléchargez l'asset de votre plateforme dans les
[prerelease `nightly`](https://github.com/mjcc30/auris/releases/tag/nightly) (seule release publiée jusqu'à la v1.0.0, #285) :

- `auris-x86_64-unknown-linux-gnu.tar.gz`
- `auris-aarch64-unknown-linux-gnu.tar.gz` (Raspberry Pi 4/5 64 bits)
- `auris-x86_64-apple-darwin.tar.gz` / `auris-aarch64-apple-darwin.tar.gz`
- `auris-x86_64-pc-windows-msvc.tar.gz` (les releases taguées ont aussi un `.zip`)

Vérifiez l'intégrité avec le fichier de checksum par cible publié à côté de l'asset, ex. `checksums-x86_64-unknown-linux-gnu.txt` (`sha256sum -c`).

```bash
tar -xzf auris-x86_64-unknown-linux-gnu.tar.gz
./auris serve --port 3000
```

## Depuis les sources

```bash
git clone https://github.com/mjcc30/auris.git && cd auris
cargo build --release
./target/release/auris serve
```

### Dépendances de build natif Linux (ex. WSL / Ubuntu / Debian)

Le build depuis les sources a besoin des en-têtes système d'OpenSSL et d'ALSA
(crates `openssl-sys` et `alsa-sys` via `cpal`) :

```bash
sudo apt update && sudo apt install -y build-essential pkg-config libssl-dev libasound2-dev
```

Sous WSL, utilisez un répertoire cible séparé pour ne pas mélanger les
artefacts Windows et Linux dans `target/` :

```bash
cd /mnt/c/Users/mjcc/Documents/GitHub/volumio-bin
CARGO_TARGET_DIR=/tmp/auris-wsl-target cargo run -- serve --port 3000
```

Alternative sans build Linux : lancer le binaire Windows via l'interop WSL
(aucune dépendance ALSA nécessaire côté Windows) :

```bash
cd /mnt/c/Users/mjcc/Documents/GitHub/volumio-bin/target/debug
./auris.exe serve --port 3000 --data-dir /tmp/auris-wsl
# puis ouvrir http://localhost:3000 dans le navigateur Windows
```

## Configuration

Fichier `<data_dir>/config.toml` (créé au premier lancement) :

```toml
port = 3000
host = "0.0.0.0"
audio_device = "Mon DAC USB"   # optionnel, défaut = périphérique par défaut
volume = 80
auto_update = true

[[sources]]
name = "NAS"
kind = "smb"
host = "192.168.1.10"
share = "music"
user = "..."
password = "..."   # fichier en permissions 600, ne jamais commiter
```

Variables d'environnement : `AURIS_PORT`, `AURIS_HOST`, `AURIS_DATA_DIR`,
`AURIS_DEVICE`, `AURIS_VOLUME`, `AURIS_AUTO_UPDATE`.

### CamillaDSP (DSP externe — convolution, FIR, correction de pièce)

Auris peut piloter une instance CamillaDSP locale (#82) : il lui envoie le flux
via une boucle virtuelle, CamillaDSP applique votre configuration (FIR,
égaliseur, convolution) puis joue sur le DAC. Si l'instance est injoignable,
Auris repasse automatiquement sur le DSP interne.

1. **Installer CamillaDSP** depuis <https://github.com/HEnquist/camilladsp/releases> :
   - **Windows** : prenez **`camilladsp-windows-amd64.zip`** (pilote **WASAPI**,
     le cas standard). La variante `camilladsp-windows-asio-amd64.zip` ne sert
     que si vous avez un driver **ASIO** installé et voulez l'utiliser — sinon
     aucun périphérique ne sera trouvé.
   - **Linux** : paquet `.deb` ou AppImage de la release. **macOS** : `.dmg`.
2. Dézippez, puis lancez `camilladsp <votre-config>.yml` (le serveur websocket
   RPC écoute par défaut sur `ws://127.0.0.1:1234` ; les configs d'exemple
   l'activent).
3. Dans Auris : **Réglages → Lecture → DSP → CamillaDSP** (ou section
   `[camilla]` de `config.toml` si l'URL diffère) :

```toml
[camilla]
enabled = true
ws_url = "ws://127.0.0.1:1234"   # websocket RPC de CamillaDSP
capture_device = "camilladsp"    # boucle virtuelle créée par CamillaDSP
```

## Commandes CLI

La référence complète — avec des sorties réellement capturées (`--help`, log de
démarrage, `version`, `audio-devices`) — est sur la page
[Référence CLI](cli.md) :

```bash
auris serve --port 3000   # UI web + lecteur (commande par défaut)
auris version             # version + infos de build
auris audio-devices       # liste les DAC détectés
auris update              # vérifie + applique une mise à jour — voir [Mises à jour](howto-updates.md)
```
