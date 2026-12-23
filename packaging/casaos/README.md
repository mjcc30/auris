# Auris on CasaOS

Auris ships as an official Docker image (`ghcr.io/mjcc30/auris`), installed as a
CasaOS **custom app**.

> **Warning:** the fix of [#935](https://github.com/mjcc30/auris/issues/935) is
> not released yet: the published `latest` image is still the old one, and its
> first scan of a large library with embedded covers can use about 2 GB of
> memory. Until the next release, do not install it on a small NAS that already
> runs many services.

## Before you install

Edit [`docker-compose.yml`](./docker-compose.yml) as needed.

1. **Music folder.** Check that `/DATA/Media/Music` holds your music
   (`ls /DATA/Media/Music`, or the CasaOS Files app). It can exist and be empty
   when the music is on another disk: then change the left side of the volume,
   `/path/to/your/music:/music:ro`.
2. **Port.** If another app already uses port 3000, pick a free one, for example
   3001, and change **both** lines: the left side of `ports` (`"3001:3000"`) and
   `x-casaos.port_map` (`"3001"`). Leave `AURIS_PORT` at `"3000"`.

The application data goes to `/DATA/AppData/auris/data`.

## Install

1. CasaOS → **Apps** → **Custom App** (the "+" icon or the ⋮ menu →
   *Custom Install*).
2. Paste the content of your `docker-compose.yml`.
3. Start the app and open `http://<casaos-ip>:3000` (or the port you picked).

## Add your music

The mounted folder is not a source yet, so the library starts empty. The
interface is in French by default; the labels below are quoted as shown.

1. Open **Sources** → **Ajouter une source** (add a source) → **Dossier local**
   (local folder).
2. Type a name, set **Chemin du dossier** (folder path) to `/music`, then click
   **Ajouter la source**.
3. Scan it with the **Scanner cette source** button on the source card. The
   published `latest` image still holds an older interface
   ([#947](https://github.com/mjcc30/auris/issues/947), fixed in the next
   release) whose card has no such button: there, open **Bibliothèque**
   (library) and click **Scanner la source**.

Your tracks then appear in **Bibliothèque**.

## Bit-perfect playback on the host DAC

The `devices: [/dev/snd]` line gives the container the host's ALSA devices. If
the host has no sound device, remove the line: Auris then drives other outputs
(DLNA, browser, multiroom).

## Update

CasaOS detects the new `latest` image; click **Update** on the app card, or run:

```bash
docker compose -f docker-compose.yml pull && docker compose -f docker-compose.yml up -d
```
