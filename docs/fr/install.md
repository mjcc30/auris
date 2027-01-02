# Installer Auris

> **Canal de release (#285) :** les paquets `.deb`, `.rpm` et flatpak arrivent avec la v0.9.1, la première version stable ; la nightly n'en contient aucun. L'[installeur Windows](#installeur-windows-exe-inno-setup) est déjà dans la nightly. `install.sh` installe la dernière version stable. Il installe la prerelease roulante **`nightly`**, rebuild chaque nuit depuis `main`, avec `--nightly` ou tant qu'aucune version stable n'existe.

## Script d'installation (Linux)

`install.sh` ne connaît que les binaires Linux : x86_64, aarch64 et ARM 32 bits (armv7).
Sous Windows, utilisez l'[installeur Windows](#installeur-windows-exe-inno-setup) ; sous
macOS, un [binaire seul](#binaires-seuls-linux-macos-windows).
Les paquets Homebrew et winget ne sont pas encore publiés.

```bash
# pour votre compte seulement, sans root :
curl -fsSL https://raw.githubusercontent.com/mjcc30/auris/main/install.sh | bash
# pour toute la machine, en root :
curl -fsSL https://raw.githubusercontent.com/mjcc30/auris/main/install.sh | sudo bash
```

Sans `--user` ni `--system`, le compte qui lance le script décide : root fait
l'installation système, tout autre compte l'installation utilisateur (#1041).

| Mode | Binaire | Données | Service | Mise à jour |
|---|---|---|---|---|
| `--user` | `~/.local/bin/auris` | `~/.local/share/auris` | `systemctl --user` (unité `~/.config/systemd/user/auris.service`, linger conseillé en headless) | depuis l'interface web ou avec `auris update`, sans `sudo` |
| `--system` | `/usr/local/bin/auris` | `/var/lib/auris` | `auris.service`, lancé sous l'utilisateur `auris`, démarre au boot | relancez la commande d'installation : votre `config.toml` est conservé, avec une copie datée |

En installation utilisateur, le binaire se remplace lui-même (#422) : il vérifie la
somme SHA-256 du téléchargement contre le fichier `checksums-<triple>.txt` officiel,
restaure l'ancien binaire (`auris.old`) en cas d'échec, et efface `auris.old` au
démarrage suivant. Une installation système ne peut pas le faire seule : le script
n'installe pas le [helper privilégié](PACKAGING.md), voir #984.

Les programmes ARM des versions 0.9.1 et 0.9.2 demandent Debian 13 ou Raspberry Pi OS 13 ;
à partir de la 0.9.3, Debian 12 suffit (#1223).

### Désinstaller

```bash
curl -fsSLO https://raw.githubusercontent.com/mjcc30/auris/main/uninstall.sh
bash uninstall.sh          # installation utilisateur
sudo bash uninstall.sh     # installation système
```

Le script retire le service et le binaire, et garde vos données. Avec `--purge`,
il efface aussi, sans demander :

- installation système : tout le dossier `/var/lib/auris` (réglages, index de la
  bibliothèque, pochettes, playlists, favoris, et tout autre fichier que vous y avez
  mis) et l'utilisateur `auris` ;
- installation utilisateur : tout le dossier `~/.local/share/auris`.

Vos dossiers de musique situés ailleurs ne sont pas touchés. Copiez d'abord le dossier
de données si vous risquez d'en avoir besoin.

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
curl -fsSL https://raw.githubusercontent.com/mjcc30/auris/main/install.sh | sudo bash
# puis : http://raspberrypi.local:3000
```

Le script installe la dernière version stable (la nightly avec `--nightly`, ou tant
qu'aucune version stable n'existe) dans `/usr/local/bin/auris` : le binaire `aarch64` sur
un système 64 bits, le binaire `armv7` sur un système 32 bits. Il installe les paquets
manquants (ALSA et ffmpeg, plus python3 sur un système 32 bits seulement), et crée l'utilisateur `auris`, le data-dir
`/var/lib/auris` et l'unité systemd `auris.service` (démarrage auto au boot). Pour le
retirer, voir [Désinstaller](#desinstaller).

## Paquet .deb (Debian / Ubuntu / Raspberry Pi OS)

Arrive avec la v0.9.1.

```bash
V=v0.9.2
curl -fsSLO "https://github.com/mjcc30/auris/releases/download/$V/auris_${V#v}-1_amd64.deb"   # ou _arm64.deb
sudo apt install ./auris_*-1_amd64.deb
# le service auris.service est activé et démarré automatiquement
```

Vérifiez l'intégrité avec le fichier `.sha256` publié à côté du paquet.
Suppression : `sudo apt remove auris` garde vos données ; `sudo apt purge auris` efface
aussi `/var/lib/auris` et l'utilisateur `auris`.

## Paquet .rpm (Fedora / RHEL / openSUSE)

Arrive avec la v0.9.1.

```bash
V=v0.9.2
curl -fsSLO "https://github.com/mjcc30/auris/releases/download/$V/auris-${V#v}-1.x86_64.rpm"  # ou .aarch64.rpm
sudo dnf install ./auris-*-1.x86_64.rpm
```

## Installeur Windows (.exe, Inno Setup)

1. Téléchargez **[auris-setup-x64.exe](https://github.com/mjcc30/auris/releases/download/nightly/auris-setup-x64.exe)**.
   Si le navigateur retient le téléchargement, choisissez de conserver le fichier.
2. Double-cliquez dessus. Si une fenêtre bleue indique « Windows a protégé votre
   ordinateur », cliquez sur **Informations complémentaires**, puis **Exécuter quand
   même** (l'installeur n'est pas signé). Répondez **Oui** quand Windows demande
   d'autoriser des modifications.
3. Choisissez la langue et cliquez sur **OK**.
   Cliquez sur **Suivant** jusqu'à **Installer**, puis **Terminer** : Auris s'ouvre dans
   votre navigateur. Si Windows pose une question sur le réseau, cliquez sur **Autoriser**.

Auris fonctionne sans fenêtre : fermer la page n'arrête pas Auris. Pour rouvrir la
page, choisissez **Auris** dans le menu Démarrer ; pour arrêter Auris, choisissez
**Arrêter Auris**. Pour mettre à jour, téléchargez et relancez l'installeur : il arrête
Auris lui-même.

Auris démarre aussi avec Windows, sans ouvrir la page, sauf si vous décochez cette case
pendant l'installation. Sur un PC avec plusieurs comptes, il démarre pour chaque personne
qui ouvre sa session, avec sa musique et ses réglages. Tant qu'une session où Auris
tourne reste ouverte, les autres comptes ouvrent ce même Auris.

Vérification facultative : comparez l'empreinte SHA-256 du fichier avec
[checksums-installer-win.txt](https://github.com/mjcc30/auris/releases/download/nightly/checksums-installer-win.txt).
Ce téléchargement est la version de développement du moment ; à partir de la v0.9.1,
l'installeur est aussi sur la
[dernière version stable](https://github.com/mjcc30/auris/releases/latest).

## Flatpak (Linux x86_64)

Arrive avec la v0.9.1.

```bash
# bundle de la release :
curl -fsSLO https://github.com/mjcc30/auris/releases/download/v0.9.2/auris.flatpak
flatpak install --user auris.flatpak
flatpak run audio.auris.Auris serve --port 3000
```

## Nix (Linux x86_64/aarch64, macOS arm64)

```bash
nix run 'github:mjcc30/auris/nix-nightly?dir=packaging/nix#auris' -- serve --port 3000
# ou : nix profile install 'github:mjcc30/auris/nix-nightly?dir=packaging/nix#auris'
```

Le flake empaquette le binaire de la release correspondant à votre plateforme
(`packaging/nix/flake.nix`, validé en CI par `nix build`). Il suit pour
l'instant le canal `nightly`, dont le binaire change à chaque build : le job
nightly ré-épingle ses hashs sur la branche roulante `nix-nightly`, installez
depuis cette branche plutôt que depuis `main`.

## Image disque prête à flasher

Depuis les [releases](https://github.com/mjcc30/auris/releases), téléchargez :

- `auris-pc-vX.Y.Z.img.xz` — PC x86_64 (Debian stable embarquée, bootable BIOS/UEFI)
- `auris-rpi-vX.Y.Z.img.xz` — Raspberry Pi 4/5 (Raspberry Pi OS Lite arm64, ssh actif au premier boot)

Les images sont construites à la demande, pas à chaque release : une version peut ne pas
en avoir. La [prerelease `nightly`](https://github.com/mjcc30/auris/releases/tag/nightly)
contient `auris-pc-nightly.img.xz` et `auris-rpi-nightly.img.xz`, qui peuvent être plus
anciennes que les binaires à côté. Le fichier `.img.sha256` est la somme de l'image
`.img` décompressée.

```bash
xz -dkc auris-rpi-vX.Y.Z.img.xz | sudo dd of=/dev/sdX bs=4M status=progress conv=fsync
# ou flashez directement le .img avec Raspberry Pi Imager
```

## Binaires seuls (Linux / macOS / Windows)

Pour les utilisateurs avancés ; sous Windows,
l'[installeur](#installeur-windows-exe-inno-setup) est la voie simple. Téléchargez
l'asset de votre plateforme dans la
[dernière version stable](https://github.com/mjcc30/auris/releases/latest) ou dans la
[prerelease `nightly`](https://github.com/mjcc30/auris/releases/tag/nightly) :

- `auris-x86_64-unknown-linux-gnu.tar.gz`
- `auris-aarch64-unknown-linux-gnu.tar.gz` (Raspberry Pi 4/5 64 bits)
- `auris-armv7-unknown-linux-gnueabihf.tar.gz` (ARM 32 bits)
- `auris-aarch64-apple-darwin.tar.gz` (Apple Silicon ; pas de build Intel)
- `auris-x86_64-pc-windows-msvc.tar.gz` (les versions stables, à partir de la v0.9.1, ont aussi un `.zip`)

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
