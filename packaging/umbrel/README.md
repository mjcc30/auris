# Auris sur Umbrel

Auris est packagé pour l'**Umbrel App Store** (`getumbrel/umbrel-apps`) : un
dossier `auris/` contenant `umbrel-app.yml`, `docker-compose.yml` et `icon.svg`
(ce répertoire `packaging/umbrel/` en est la source).

## Publier / mettre à jour

1. Forker `getumbrel/umbrel-apps`, copier ce dossier dans `auris/`.
2. Ouvrir une PR. À chaque release d'Auris : bump `version` dans
   `umbrel-app.yml` **et** le tag de l'image dans `docker-compose.yml`
   (`ghcr.io/mjcc30/auris:X.Y.Z` — publié par le workflow `docker.yml` du tag
   `vX.Y.Z`, après l'approbation `release` de ce run).

## Test local (sans UmbrelOS)

```bash
APP_PORT=3000 APP_DATA_DIR=$PWD/.umbrel-test \
  docker compose -f packaging/umbrel/docker-compose.yml up
# UI : http://localhost:3000
```

## Lecture bit-perfect sur le DAC de l'hôte

La ligne `devices: [/dev/snd]` donne au conteneur l'accès ALSA de l'hôte
(UmbrelOS tourne le conteneur en root dans l'image officielle). Listez les
DAC disponibles depuis l'UI (Réglages → Sortie audio) ou :

```bash
docker exec <conteneur-auris> auris audio-devices
```

Sans `/dev/snd`, Auris reste pleinement utilisable vers d'autres sorties :
DLNA, navigateur (« Jouer ici »), multiroom, Bluetooth.

## Musique

Deux options :

- monter votre musique dans `${APP_DATA_DIR}/music` (symlink vers
  `${UMBREL_ROOT}/...` ou copie) puis déclarer `/music` comme source locale ;
- ou ne rien monter et déclarer directement votre NAS en **SMB/CIFS** ou
  **UPnP/DLNA** dans l'UI — aucun montage de volume requis.
