# Auris sur CasaOS

Auris est distribué comme image Docker officielle (`ghcr.io/mjcc30/auris`),
installable en un clic comme **application custom** CasaOS.

## Installation

1. CasaOS → **Apps** → **Custom App** (icône « + » / menu ⋮ → *Custom Install*).
2. Collez le contenu de [`docker-compose.yml`](./docker-compose.yml), ou importez
   ce dossier comme source d'app.
3. Adaptez les chemins `volumes` à votre arborescence (`/DATA/AppData/auris/data`
   pour la persistance, `/DATA/Media/Music` pour la musique).
4. Lancez : l'UI est disponible sur `http://<ip-casaos>:3000`.

## Lecture bit-perfect sur le DAC de l'hôte

La ligne `devices: [/dev/snd]` donne au conteneur l'accès ALSA de l'hôte.
Sans elle, retirez la ligne : Auris pilotera alors d'autres sorties
(DLNA, navigateur, multiroom).

## Mise à jour

CasaOS détecte la nouvelle image `latest` ; cliquez **Update** sur la carte
de l'app, ou :

```bash
docker compose -f docker-compose.yml pull && docker compose -f docker-compose.yml up -d
```
