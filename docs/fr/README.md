# Auris

Lecteur audiophile cross-plateforme en **un seul binaire Rust** — l'esprit Volumio, en natif.

> **Mots-clés** : *self-hosted music server*, *bit-perfect music player*,
> **alternative à Volumio / moOde / Navidrome / Roon**, NAS (SMB/CIFS, DLNA/UPnP),
> DAC USB jusqu'au DSD256 (DoP), API Subsonic + MPD, interface web/PWA, Docker,
> Raspberry Pi, sans cloud, AGPL v3. Voir le
> [comparatif des alternatives à Volumio](../en/alternatives.md).

- Musique hébergée sur un **NAS** (SMB/CIFS, UPnP/DLNA, HTTP) ou en local
- Sortie **bit-perfect** vers un DAC USB, du PCM jusqu'au **DSD256** (via DoP)
- Pilotable depuis n'importe quel navigateur (téléphone, tablette, PC) avec une interface **style Spotify**
- **Avis de mise à jour** depuis les releases GitHub : Auris n'installe jamais une mise à jour tout seul
- Clé en main : **Raspberry Pi**, Linux, macOS, Windows — un seul fichier à lancer

![Interface web Auris — accueil](../assets/screenshot-home.png)

[![CI](https://github.com/mjcc30/auris/actions/workflows/ci.yml/badge.svg)](https://github.com/mjcc30/auris/actions/workflows/ci.yml)
[![License: AGPL v3](https://img.shields.io/badge/License-AGPL%20v3-blue.svg)](https://www.gnu.org/licenses/agpl-3.0.html)
[![Release](https://img.shields.io/github/v/release/mjcc30/auris)](https://github.com/mjcc30/auris/releases)

> Licence **AGPL v3** : le code est libre, et toute version modifiée distribuée doit
> remettre son code source à disposition. Voir [MANIFESTO.md](MANIFESTO.md).

## Démarrage rapide

### Windows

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
**Arrêter Auris**. Pour mettre à jour, téléchargez et relancez l'installeur.

Vérification facultative : comparez l'empreinte SHA-256 du fichier avec
[checksums-installer-win.txt](https://github.com/mjcc30/auris/releases/download/nightly/checksums-installer-win.txt).
Ce téléchargement est la version de développement du moment ; à partir de la v0.9.1,
l'installeur est aussi sur la
[dernière version stable](https://github.com/mjcc30/auris/releases/latest).

### Raspberry Pi / Linux

```bash
# Raspberry Pi / Linux — installation en une ligne :
curl -fsSL https://raw.githubusercontent.com/mjcc30/auris/main/install.sh | sudo bash

# puis ouvrir depuis n'importe quel appareil du réseau :
http://<ip-de-la-machine>:3000
```

Autres méthodes : paquet `.deb` / `.rpm`, bundle flatpak, `nix run …#auris`, ou image
disque prête à flasher (PC x86_64 / Raspberry Pi), voir
[docs/fr/install.md](install.md). Les paquets `.deb`, `.rpm` et flatpak arrivent avec la
v0.9.1. Les paquets Homebrew et winget ne sont pas encore publiés.

Depuis les sources :

```bash
git clone https://github.com/mjcc30/auris.git && cd auris
cargo run -- serve --port 3000
```

### Quelle version tourne ? Comment mettre à jour ?

Chaque build embarque un **tampon** (commit git + date de compilation), affiché en bas
de la sidebar de l'UI (`v0.9.0 · v0.8.0-12-g970d363`) — il apparaît donc sur vos captures
d'écran, et au survol (titre) avec la date exacte. Trois façons de le lire :

```bash
auris version                          # ex. : auris 0.9.0 (v0.8.0-12-g970d363, build 2026-11-30 21:05 UTC)
curl -s http://127.0.0.1:3000/api/system/info   # JSON : version, git, build_time, os, arch…
# ou simplement : survolez le bas de la sidebar dans l'UI
```

Mise à jour :

```bash
auris update        # télécharge et remplace le binaire depuis les releases GitHub (puis relancez)
```

Depuis les sources : `git pull`, rebuild de l'UI (`cd ui && npm run build`) puis
`cargo build --release -p auris`, et **tuez l'ancienne instance** avant de relancer
(sinon c'est elle qui répond encore sur le port 3000) :

```bash
# Windows
netstat -ano | findstr :3000     # repérez le PID
taskkill /F /PID <pid>
# Linux/macOS
lsof -ti :3000 | xargs -r kill
./target/release/auris serve --port 3000
```

## Auris vs Volumio, moOde, Navidrome, Roon

| Critère | **Auris** | Volumio | moOde | Navidrome | Roon |
|---|---|---|---|---|---|
| Licence / prix | **AGPL v3, gratuit** | MIT, freemium | GPL v3, gratuit | GPL v3, gratuit | ~15 €/mois |
| Forme | **Un seul binaire Rust** (~15 Mo) | Image OS ~1 Go | Image OS ~1 Go | Binaire/Docker | Serveur + abonnement |
| NAS (SMB, UPnP, HTTP) | ✅ | ✅ | ✅ | ✅ | ⚠️ |
| DAC bit-perfect | ✅ PCM DXD, **DSD256 (DoP)** | ✅ | ✅ | ⚠️ | ✅ |
| Interface web mobile | ✅ style Spotify | ✅ | ✅ | ✅ | ✅ |
| Apps mobiles natives | ✅ via **API OpenSubsonic** | ⚠️ payant | ⚠️ | ✅ | ✅ |
| Mise à jour auto | ⚠️ vérifie, vous installez | ⚠️ | ⚠️ | ✅ | ✅ |
| Enregistrement radios web | ✅ (découpe auto) | ❌ | ❌ | ❌ | ❌ |

Comparatif détaillé et FAQ (« alternative à Volumio », « serveur musique auto-hébergé ») :
[**docs/alternatives.md**](../en/alternatives.md) (publié aussi sur le site GitHub Pages).

## Plateformes

| Plateforme | Cible | Statut |
|---|---|---|
| Raspberry Pi 4/5 (64 bits) | `aarch64-unknown-linux-gnu` | ✅ CI |
| Linux x86_64 | `x86_64-unknown-linux-gnu` | ✅ CI |
| macOS Apple Silicon | `aarch64-apple-darwin` | ✅ CI |
| Windows x86_64 | `x86_64-pc-windows-msvc` | ✅ CI |

## Architecture

```
crates/
├── auris/          binaire final (CLI : serve, update, audio-devices, version)
├── auris-core/     modèles + erreurs
├── auris-sources/  local, SMB (NAS), HTTP, UPnP/DLNA
├── auris-player/   décodage PCM (symphonia) + DSD (DSF/DFF → DoP), sortie cpal
├── auris-store/    port de stockage : adaptateur SQLite (utilisé), sled (anciennes bibliothèques)
├── auris-library/  index de la bibliothèque, scan, recherche, pochettes
├── auris-web/      API REST + WebSocket + UI embarquée (rust-embed)
└── auris-updater/  self-update depuis les releases GitHub
ui/                 interface web (Vite + TypeScript), compilée puis embarquée dans le binaire
docs/               spécifications, charte graphique, API, système de plugins, site vitrine
```

Un seul binaire = zéro dépendance externe à installer (hors bibliothèque système audio :
`libasound2` sur Linux, présente par défaut sur Raspberry Pi OS).

## Documentation

- [Spécifications techniques](../en/SPECIFICATIONS.md)
- [Alternatives à Volumio, moOde, Navidrome, Roon — comparatif FR](../en/alternatives.md)
- [Fonctionnalités (MoSCoW)](../en/FEATURES.md) et [user stories](../en/USER_STORIES.md)
- [Charte graphique](../en/CHARTE_GRAPHIQUE.md)
- [API REST v1 + WebSocket](../en/API.md)
- [Build depuis les sources — cargo, nix, docker](../en/BUILD.md)
- [Système de plugins communautaires](../en/PLUGIN_SYSTEM.md)
- [Roadmap & jalons](../en/ROADMAP.md)
- [Kanban (board projet)](../en/BOARD.md)
- [Manifeste](MANIFESTO.md)

## Contribuer

Voir [CONTRIBUTING.md](CONTRIBUTING.md) : commits conventionnels (vérifiés en CI par
cocogitto), TDD (tests exigés avec le code), couverture minimale, revues de PR.
Le board kanban et les labels sont décrits dans [docs/BOARD.md](../en/BOARD.md).

Code of conduct : [CODE_OF_CONDUCT.md](CODE_OF_CONDUCT.md).
Signaler un bug : [issue guidée](https://github.com/mjcc30/auris/issues/new?template=bug_report.yml) (ou bouton « Signaler un bug » dans Réglages) — voir [docs/BUG_REPORTING.md](../en/BUG_REPORTING.md).
Signaler une faille : [SECURITY.md](SECURITY.md) (divulgation privée, pas d'issue publique).

## Licence

[AGPL v3](LICENSE) — © 2026 contributeurs Auris.
