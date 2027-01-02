# Référence CLI

Auris est un **binaire unique** avec des sous-commandes. Chaque bloc de sortie
ci-dessous a été **capturé lors d'une vraie exécution** d'un build `nightly` —
pas retapé à la main.

## `auris --help`

```text
Lecteur audiophile cross-plateforme (style Volumio) en Rust

Usage: auris [COMMAND]

Commands:
  serve            Start the server (web UI + player). Default command
  update           Check and apply an update from GitHub
  audio-devices    List detected audio output devices (DACs)
  audio-dop-setup  On Windows, writes the DAC's WASAPI "Default Format" as 24-bit PCM at the DoP carrier so .dsf files play in native DoP. Run while idle (no playback), then replug the DAC or restart the Windows audio service for the engine to adopt the format
  usb-devices      List detected removable disks (USB sticks, external drives)
  shortcut         Install a Desktop shortcut + a Windows startup launch
  version          Print the version
  help             Print this message or the help of the given subcommand(s)

Options:
  -h, --help     Print help
  -V, --version  Print version
```

## `auris serve --help`

```text
Start the server (web UI + player). Default command

Usage: auris serve [OPTIONS]

Options:
      --port <PORT>          Port of the web UI [env: AURIS_PORT=] [default: 3000] [env: AURIS_PORT=]
      --host <HOST>          Listen address [env: AURIS_HOST=] [default: 0.0.0.0] [env: AURIS_HOST=]
      --data-dir <DATA_DIR>  Data directory (library, config) [env: AURIS_DATA_DIR=] [env: AURIS_DATA_DIR=]
      --device <DEVICE>      DAC name to use (see `auris audio-devices`) [env: AURIS_DEVICE=] [env: AURIS_DEVICE=]
      --volume <VOLUME>      Initial volume 0-100 [env: AURIS_VOLUME=] [default: 80] [env: AURIS_VOLUME=]
      --no-auto-update       Disable the automatic update [env: AURIS_AUTO_UPDATE=] [env: AURIS_AUTO_UPDATE=]
      --no-open              Do not open the browser automatically at startup [env: AURIS_NO_OPEN=] [env: AURIS_NO_OPEN=]
  -h, --help                 Print help
```

Chaque option a aussi un équivalent en variable d'environnement (indiqué par
clap via `[env: ...]`).

## `auris serve` — vrai log de démarrage

Capturé avec `auris serve --port 4199 --data-dir /tmp/auris-cli-demo` (couleurs
ANSI retirées) :

```text
2026-12-09T14:20:00.180745Z  INFO auris::app: config créée: /tmp/auris-cli-demo/config.toml
2026-12-09T14:20:00.180765Z  INFO auris::app: data-dir: /tmp/auris-cli-demo
2026-12-09T14:20:00.181289Z  INFO auris::app: 4 source(s) configurée(s)
2026-12-09T14:20:00.181948Z  INFO auris::app: bibliothèque: 0 pistes indexées
2026-12-09T14:20:00.183395Z  INFO auris_web::mpd: serveur MPD: 0.0.0.0:6600
2026-12-09T14:20:00.185446Z  INFO auris_web: interface web: http://0.0.0.0:4199
```

Lecture du log : chemin du fichier de config → data-dir → nombre de sources
configurées → taille de la bibliothèque indexée (0 au premier lancement) →
serveur MPD (pour les clients compatibles Subsonic) → URL de l'interface web.

## `auris version`

```text
auris 0.9.0 (nightly-164-g9910b0d-dirty, build 2026-12-09 14:18 UTC)
```

La chaîne embarque le **canal** (`nightly`), le `git describe` et la date de
build — à copier dans chaque rapport de bug (voir
[Signaler un bug](BUG_REPORTING.md)).

## `auris audio-devices`

```text
  Discard all samples (playback) or generate zero samples (capture)
    taux: [1, 4294967295]
    I24 (DoP/DSD): true  f32: true  canaux max: 64
```

Liste les périphériques de sortie de l'OS avec leurs fréquences supportées et
leur capacité DoP (`I24 (DoP/DSD): true` = le périphérique peut transporter un
flux DSD en DoP). Sur une machine sans DAC (VM, WSL, CI), seul le périphérique
nul (« Discard all samples ») apparaît — c'est normal. Utilisez
`--device "<nom>"` pour cibler un vrai DAC (les noms viennent de cette commande).

## Autres sous-commandes

| Commande | Plateforme | Rôle |
|---|---|---|
| `auris update` | toutes | Vérifie + applique une mise à jour depuis les releases GitHub — voir [Mises à jour](howto-updates.md) |
| `auris audio-dop-setup` | Windows | Écrit le « Default Format » WASAPI du DAC en PCM 24 bits à la fréquence porteuse DoP pour lire les `.dsf` en DoP natif. Lancer à vide, puis rebrancher le DAC ou redémarrer le service audio Windows |
| `auris usb-devices` | toutes | Liste les disques amovibles (clés USB, disques externes) connus de l'OS |
| `auris shortcut` | Windows | Installe un raccourci Bureau + un lancement au démarrage |

## Variables d'environnement

| Variable | Option équivalente | Défaut |
|---|---|---|
| `AURIS_PORT` | `--port` | `3000` |
| `AURIS_HOST` | `--host` | `0.0.0.0` |
| `AURIS_DATA_DIR` | `--data-dir` | répertoire de données de l'OS + `/auris` (`/var/lib/auris` avec le service systemd, `~/.local/share/auris` en utilisateur, Roaming AppData sur Windows) |
| `AURIS_DEVICE` | `--device` | périphérique par défaut du système |
| `AURIS_VOLUME` | `--volume` | `80` |
| `AURIS_AUTO_UPDATE` | `--no-auto-update` | mise à jour activée |
| `AURIS_NO_OPEN` | `--no-open` | le navigateur s'ouvre au démarrage |
| `AURIS_YTDLP` | — | chemin du binaire `yt-dlp` utilisé par la source YouTube |
| `AURIS_ARCHIVE_API` | — | base de l’API archive.org de la source Internet Archive (bouchon local dans les tests) |
| `AURIS_LIBRARY_STORE` | — | pour des essais, temporaire : `sqlite` convertit la bibliothèque en SQLite au démarrage suivant et garde l'ancien dossier. Non définie : rien ne change |

Les mêmes variables sont lues sous systemd / Docker / Yunohost, ex.
`Environment="AURIS_PORT=3000"` dans l'unité.
