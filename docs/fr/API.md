# API REST v1 + WebSocket — Auris

Base : `http://<hôte>:3000`. Toutes les réponses sont en JSON. Les erreurs :
`{"error": "<message>"}` avec un code HTTP 4xx/5xx. Une requête de navigateur
venant d'une autre origine (hôte de l'`Origin` différent de `Host` /
`X-Forwarded-Host`) reçoit un 403 ; les clients sans `Origin` (curl, apps)
ne sont pas concernés (#589).

## Lecteur

| Méthode | Route | Body | Description |
|---|---|---|---|
| GET | `/api/state` | — | état complet du lecteur (`PlayerState`) |
| POST | `/api/player/play` | `{uri}` ou `{track_id}` ou `{queue:[Track], index}` | joue |
| POST | `/api/player/pause` · `/resume` · `/stop` · `/next` · `/prev` | — | contrôles |
| POST | `/api/player/seek` | `{secs: number}` | position |
| POST | `/api/player/volume` | `{volume: 0-100}` | volume |
| POST | `/api/player/mute` | `{muted: bool}` | muet |
| POST | `/api/player/repeat` | `{mode: "off"|"all"|"one"}` | répétition |
| POST | `/api/player/shuffle` | `{enabled: bool}` | aléatoire |

`PlayerState` :

```json
{
  "status": "playing|paused|stopped",
  "current": { "id": "...", "title": "...", "artist": "...", "album": "...",
               "duration_secs": 245.3, "uri": "src://...", "format": {"kind":"pcm","sample_rate":96000,"bits":24,"channels":2}, ... },
  "position_secs": 12.4, "duration_secs": 245.3,
  "volume": 80, "muted": false, "repeat": "off", "shuffle": false,
  "queue": [ /* Track[] */ ], "queue_index": 0,
  "audio_device": "DAC USB", "current_format": {"kind":"dsd","sample_rate":5644800,"channels":2},
  "resolved": {"uri": "src://yt/video/abc", "source_id": "yt", "source_name": "YouTube", "origin": "search"}
}
```

`resolved` (#833) n'est présent que pour un titre Spotify ou un titre d'une
source Deezer (#1217) dont la copie est connue : la copie réellement jouée, lue
dans la mémoire des correspondances — `origin`
vaut `"chosen"` (choisie par l'utilisateur, #832) ou `"search"` (trouvée par la
recherche automatique, gardée pour la vie du processus). Lectures simples, sans
réseau ; absent pour toute autre piste. Le `format` d'une piste peut aussi être
`{"kind":"codec","codec":"mp3"}` quand la source connaît le codec mais pas les
paramètres du flux sans l'ouvrir (extrait Deezer de 30 s, fichier archive.org
jugé par son extension) — aucun taux, profondeur ou canal n'est inventé (#780).

## File d'attente

| Méthode | Route | Description |
|---|---|---|
| GET | `/api/queue` | la file |
| POST | `/api/queue` | ajoute une `Track` |
| POST | `/api/queue/add` | `{uri}` ajoute un fichier **ou tout un dossier** (`src://id/...`) |
| DELETE | `/api/queue/{index}` | retire |
| POST | `/api/queue/clear` | vide (et stoppe) |

## Bibliothèque

| Méthode | Route | Description |
|---|---|---|
| GET | `/api/library/tracks` | toutes les pistes |
| GET | `/api/library/albums` | albums (+ `cover_url`) |
| GET | `/api/library/albums/{id}` | `{album, tracks, cover_url}` |
| GET | `/api/library/artists` | artistes |
| GET | `/api/library/artists/{id}` | `{artist, albums, tracks, cover_url}` — page artiste complète |
| GET | `/api/library/search?q=...` | recherche plein texte (titre/artiste/album/genre) sur les pistes. `sources` (services en ligne) garde 30 résultats par service, comptés à part pour ce qui se lit et pour les dossiers ; `total` les compte tous |
| GET | `/api/library/cover/{track_id}` | image (JPEG/PNG) |
| GET | `/api/lyrics/{track_id}` | paroles : `{source: "tag"|"lrclib"|"none", plain, synced: [[secs, ligne], ...]}` — tag USLT/LYRICS embarqué (LRC) d'abord, repli [lrclib.net](https://lrclib.net) ; piste inconnue → 400. Une piste hors bibliothèque (lien Spotify, URL directe — volontairement non enregistrée, #777) retombe sur la piste courante ou de la file du moteur avec le même id (#833) : `{source: "none"}` avec paroles vides, sans sonder le flux ni interroger lrclib |
| GET | `/api/infos/{track_id}` | infos lecture en cours : métadonnées, `album_info`, `comment` (tag COMM) et `bio` Wikipedia de l'artiste (`bio_source`: `cache` bibliothèque / `wikipedia` / `none`) ; piste inconnue → 400. Même repli hors bibliothèque que `/api/lyrics` (#833) : les champs de la piste déjà connus du serveur, `bio` lue depuis le cache sled uniquement (pas de requête Wikipedia, pas d'écriture dans la bibliothèque), `album_info`/`musicbrainz` null |
| GET | `/api/library/albums/{id}/export` | exporte l'album en ZIP (pistes + pochettes) |
| POST | `/api/library/scan` | `{source_id?}` lance un scan (toutes sources si omis) |
| GET | `/api/library/scan/status` | progression du scan |

## Sources & navigation

| Méthode | Route | Description |
|---|---|---|
| GET | `/api/sources` | sources configurées |
| POST | `/api/sources` | ajoute une source (id unique requis, sinon 400) |
| DELETE | `/api/sources/{id}` | supprime |
| PATCH | `/api/sources/{id}` | `{enabled}` active/désactive (persisté) |
| PUT | `/api/sources/{id}` | remplace la source (corps = source complète, `id` identique requis, sinon 400 ; persisté) |
| POST | `/api/sources/{id}/test-playback` | sonde de lecture (#538/#540, Qobuz & Tidal) : résout côté serveur l'URL signée d'une piste — corps `{trackId?}` (défaut : premier favori audio) ; l'URL n'est jamais renvoyée, seulement `{ok, track_id, track, format}` |
| GET | `/api/browse?uri=...` | contenu d'un dossier (`src://id/...`, `upnp://...`, URL m3u) |
| GET | `/api/browse/tree?uri=...` | parcours **récursif** (fichiers audio ; un fichier = lui-même) |
| GET | `/api/browse/cover?uri=...` | pochette d'un dossier : `cover.jpg`/`folder.jpg`/… du dossier, sinon pochette embarquée du 1er fichier audio (404 si aucune). Un titre d'un service en ligne (Qobuz, Tidal, Deezer, Jamendo, YouTube) reçoit l'image de son service, prise dans la liste qui l'a montré |
| GET | `/api/usb/devices` | disques amovibles détectés par l'OS (`[{label, path}]`) |
| GET | `/api/upnp/discover` | serveurs UPnP du LAN |
| POST | `/api/spotify/resolve` | `{url}` (lien `open.spotify.com/…` ou `spotify:…` : piste, album, playlist, artiste) → `{kind, name, tracks, cover_url?, artist?, year?}`, lu sans compte (#582) : la page embed fournit un jeton anonyme, puis l'album ou la playlist entière est lue par l'API du lecteur web (#852 ; la page embed, 100 pistes au plus, sert de repli). `cover_url`, `artist` (artistes de l'album ou propriétaire de la playlist) et `year` alimentent l'en-tête de la vue album. Une piste présente dans la bibliothèque garde son URI ; les autres reçoivent `spotify:track:<id>`, cherchée sur Qobuz, Tidal puis YouTube au moment de la lecture. Les jouer avec `POST /api/player/play {queue, index}`. Un artiste donne son top 10 |
| GET | `/api/spotify/candidates?uri=spotify:track:<id>` | copies du titre trouvées sur Qobuz, Tidal, archive.org et YouTube (#832) : 5 au plus `[{source_id, source_name, uri, title, duration_secs, duration_gap_secs, accepted, chosen}]`, la copie choisie d'abord, puis celles que les règles de correspondance acceptent (`accepted`), puis les autres. `duration_gap_secs` = écart avec la durée Spotify, `null` si l'une est inconnue. Lit open.spotify.com et lance une recherche par source (un appel yt-dlp pour YouTube). 400 avec un message qui nomme la cause quand rien n'a pu être cherché (aucune source de recherche activée, limite de YouTube, yt-dlp absent) |
| PUT | `/api/spotify/match` | `{uri, chosen}` → `{uri, chosen}` : joue désormais `chosen` (URI `src://…` d'une source configurée, ou URL `http(s)://`) pour le titre Spotify `uri` (#832). Gardé sur cette machine seulement (arbre `match_overrides` de la bibliothèque) ; la lecture ne lit plus open.spotify.com et ne cherche plus. 400 si `uri` n'est pas un titre, si `chosen` est une URI `spotify:` ou si sa source n'existe pas |
| DELETE | `/api/spotify/match?uri=spotify:track:<id>` | oublie la copie choisie → `{removed}` (`false` s'il n'y en avait pas) ; la lecture suivante cherche à nouveau (#832) |

## Import / export & playlists

| Méthode | Route | Description |
|---|---|---|
| POST | `/api/transfer/copy` | `{from, to}` copie fichier/dossier entre sources (`src://a/x` → `src://b/y`) → `{files, bytes, dirs, errors}` ; destination en lecture seule ou chemin `..` → 400 |
| GET | `/api/export?uri=...&name=...` | exporte un fichier/dossier en **ZIP** (attachement) |
| GET | `/api/playlists` | liste des listes de lecture |
| POST | `/api/playlists` | `{name, track_ids?}` ; sans `track_ids` = sauvegarde de la file courante |
| GET | `/api/playlists/{id}` | `{playlist, tracks}` (pistes résolues) |
| DELETE | `/api/playlists/{id}` | supprime |
| POST | `/api/playlists/{id}/play` | joue la liste |

Création d'une source SMB :

```json
{ "name": "NAS", "kind": "smb", "host": "192.168.1.10", "share": "music",
  "user": "...", "password": "...", "base_path": "" }
```

(`kind`: `local` `{path}` (dossier, ex. NTFS monté), `usb` `{path}` (clé/disque
amovible, inscriptible), `smb` `{host,share,user,password,base_path?}` (NAS,
inscriptible), `radio` `{url}` (flux), `http` `{base_url?}`, `upnp` `{url}`.
Les sources `local`, `usb` et `smb` sont **inscriptibles** : on peut y copier
depuis n'importe quelle autre source. Les URI `src://` acceptent l'encodage
percent (`%20`) ou les espaces bruts dans le chemin.)

## Audio & système

| Méthode | Route | Description |
|---|---|---|
| GET | `/api/audio/devices` | DAC détectés sur **tous** les hôtes audio (WASAPI/ALSA/CoreAudio…), dédupliqués : un DAC branché à chaud apparaît sans redémarrer (capacités, taux, `is_default`) |
| POST | `/api/audio/device` | `{name?}` sélectionne le DAC — nom validé contre la liste réelle (400 + liste des noms si inconnu), bascule la lecture en mode `local` et **persiste** `audio_device` + `output_mode` dans `config.toml` (`null` = sortie par défaut de l'OS) |
| GET | `/api/system/info` | version, OS, uptime, counts |
| GET | `/api/system/update` | dernière vérification de mise à jour (`?refresh=true` force une nouvelle vérification GitHub, #402) |
| POST | `/api/system/update` | applique la mise à jour (redémarrage requis) |
| GET | `/api/system/storage` | usage disque du data-dir (`used/total/free_bytes`) |
| GET | `/api/system/logs` | 400 dernières lignes du journal (texte brut, ANSI retiré) |
| POST | `/api/system/reset` | reset usine : body `{"confirm":"RESET"}` (sinon 400) |
| POST | `/api/system/reboot` | redémarre la machine (`power_control`, actif par défaut #534 ; 403 si `false` explicite) |
| POST | `/api/system/shutdown` | éteint la machine (`power_control`, actif par défaut #534 ; 403 si `false` explicite) |

## Sortie Bluetooth (#34)

Sous Linux, Auris pilote BlueZ avec `bluetoothctl` ; sous Windows, l'appairage
se fait dans les réglages du système. Les routes sont décrites dans
[la version anglaise](../en/API.md).

`GET /api/bluetooth/status` donne `adapter_on` et `adapter_state` (#1107), lus
avec `bluetoothctl show` et, sous Linux, `/sys/class/rfkill` (sans `sudo`).
`adapter_on` ne vaut `true` que pour `on` ; pour les quatre derniers états,
`error` dit le problème, et le scan, l'appairage et la connexion répondent 400
avec le même message.

| `adapter_state` | Signification | Que faire |
|---|---|---|
| `on` | l'adaptateur est allumé | rien |
| `off` | éteint | rien : le scan, l'appairage et la connexion l'allument |
| `blocked` | le système bloque la radio (`PowerState: off-blocked`, ou blocage logiciel rfkill) | lancer une fois `sudo rfkill unblock bluetooth` sur la machine. Auris ne lance jamais `sudo` et ne débloque jamais la radio lui-même |
| `hard_blocked` | un interrupteur ou un bouton physique bloque la radio (blocage matériel rfkill) | réactiver la radio avec lui : `rfkill unblock` ne peut pas lever ce blocage |
| `absent` | aucun contrôleur (`No default controller available`) | vérifier l'adaptateur avec `bluetoothctl list` |
| `unknown` | `bluetoothctl` n'a rien répondu (aussi la valeur quand `available` vaut `false`) | vérifier `systemctl status bluetooth` |

Avec les versions de BlueZ sans ligne `PowerState` (5.66 et 5.72 par défaut),
le blocage vient de rfkill. `show` ne nomme pas l'adaptateur qu'il décrit : avec
plusieurs adaptateurs Bluetooth, un blocage n'est signalé que s'ils sont tous
bloqués ; le scan, l'appairage et la connexion le disent quand même si
`power on` est refusé.

### Actions

`pair`, `connect`, `disconnect`, `trust` et `remove` attendent la réponse de
BlueZ (#1107) : 200 veut dire que c'est fait, 400 `{"error"}` que c'est refusé
(avec la raison donnée par BlueZ), ou sans réponse après 45 s. Un appareil vu par
un scan est vite oublié : l'erreur dit alors de le remettre en mode appairage et
de relancer la recherche. Sans `bluetoothctl`, elle nomme le paquet à installer
(`bluez`) ou renvoie vers les réglages du système. La reconnexion au démarrage
essaie tous les appareils de confiance à la fois, et ne sélectionne le
périphérique préféré que s'il est connecté.

## Réglages (menu « Réglages » façon Volumio Nova)

| Méthode | Route | Description |
|---|---|---|
| GET | `/api/settings` | réglages courants (persistés dans `config.toml`, section `[settings]`) |
| PUT | `/api/settings` | remplace les réglages (validés, 400 si invalide), appliqués à chaud au moteur |

Sections : `playback` (courbe de volume, `max_volume`, `volume_mode` software/disabled,
gapless, resampling, `dsd_mode`, `sleep_timer` en minutes (one-shot, null = off),
`wake_time` « HH:MM » heure locale (null = off), `eq` : égaliseur paramétrique
`{enabled, bands: [{freq_hz, gain_db}]}` 10 bandes ISO 31 Hz – 16 kHz, ±20 dB),
`appearance` (thème dark/light/system, `accent` `#RRGGBB`, `background`),
`system` (`device_name`, `timezone`), `network` (`hostname`),
`sources` (`metadata_discovery`). `PlayerState` expose aussi `max_volume` et
`volume_mode` pour que l'UI masque le volume en mode bit-perfect.

| Méthode | Route | Description |
|---|---|---|
| GET | `/api/alarms` | état des alarmes : `{sleep_timer, sleep_remaining_secs, wake_time}` |

Une tâche de fond (1 tick/s) applique les alarmes : à l'expiration de la minuterie de
sommeil, la lecture passe en pause (one-shot) ; à l'heure de réveil, la lecture reprend
(pause → resume, arrêté → rejoue la file). Les deux envoient un événement WS `alarm`.
L'égaliseur est appliqué dans le callback audio (biquads RBJ, avant le gain de volume),
sur le DAC local comme en « Jouer ici », et se met à jour à chaud sans coupure.

## « Jouer ici » (sortie navigateur)

| Méthode | Route | Description |
|---|---|---|
| POST | `/api/player/output` | `{ "mode": "local" \| "browser" \| "cast", "client"?: "<id>" }` — « Jouer ici » : le navigateur courant devient la sortie audio ; le mode est **persistant** (`output_mode` dans `config.toml`). Avec `client` (#668), seule cette interface reçoit le flux `/ws/audio` (cible non persistée) |
| GET | `/api/player/clients` | `{ "clients": [{ "id", "name" }], "target": "<id>" \| null }` — appareils dont l'interface est ouverte (`/ws?client=<id>&name=<nom>`) et cible de « Jouer ici » (#668) |
| WS | `/ws/audio` | flux binaire : trame texte `audio_spec` (JSON) puis PCM f32 LE entrelacé, post-gain (volume UI actif) |

`PlayerState.output_mode` = `"local"`, `"browser"` ou `"cast"`.

## Sortie Chromecast (CastV2) (#28)

La découverte est mDNS (`_googlecast._tcp.local.`, requête QU depuis un port éphémère
— fonctionne même si le port 5353 est tenu par un autre service) ; l'ajout manuel par
IP est possible si le mDNS est bloqué. Le canal CastV2 est en TLS vers `host:8009`
(certificat auto-signé accepté — standard Cast). L'audio réutilise le chemin « Jouer
ici » : le moteur mute le DAC local et sert le PCM s16le en live sur la route **publique**
ci-dessous (comme DLNA, le récepteur n'envoie pas d'identifiants), puis envoie `LOAD`
(`streamType: LIVE`, `audio/L16; rate=…; channels=2`) au Default Media Receiver
(`CC1AD845`) ; un changement de format re-LOAD le flux.

| Méthode | Route | Description |
|---|---|---|
| GET | `/api/cast/devices` | `{available, scanning, devices[], active, log, error}` — `devices[]` = `{id, name, host, port, model, txt}` |
| POST | `/api/cast/scan` | `{"on": bool}` — scan mDNS one-shot |
| POST | `/api/cast/add` | `{"host": "192.168.1.50[:8009]", "name"?, "port"?}` — ajout manuel (`id = manual:<host>:<port>`), 400 si adresse invalide |
| POST | `/api/cast/connect` | `{"id": …}` — ouvre le canal CastV2 vers l'appareil |
| POST | `/api/cast/disconnect` | ferme le canal |
| POST | `/api/cast/output` | `{"id": …}` — caste sur cet appareil : le moteur passe en `OutputMode::Cast`, `LOAD` est envoyé, persisté `audio_device="cast:<nom>"` + `output_mode="cast"` |
| POST | `/api/cast/stop` | STOP sur la session media, canal fermé, retour au DAC local (`output_mode="local"`) |
| GET | `/cast/stream` | flux PCM live **public** (`audio/L16; rate=…; channels=2`, chunked) lu par le récepteur |

`cast.enabled` dans `[settings]` conditionne la découverte et les routes `/api/cast/*`.

## Liens de partage (v0.6)

| Méthode | Route | Description |
|---|---|---|
| GET | `/api/shares` | liens actifs, chacun avec son `url` (`/share/<token>`) |
| POST | `/api/shares` | `{kind: "track"\|"album"\|"playlist", id, expires_in_secs?}` → 201 + lien ; ressource inconnue → 400 |
| DELETE | `/api/shares/{token}` | révoque le lien (404 si inconnu) |
| GET | `/api/public/shares/{token}` | JSON public : métadonnées + pistes avec `stream_url` |
| GET | `/share/{token}` | mini-page HTML publique façon Nova (lecteur audio intégré, liste de pistes) |
| GET | `/share/{token}/stream` | flux audio d'un lien « piste » (Content-Type selon l'extension) |
| GET | `/share/{token}/stream/{track_id}` | flux d'une piste d'un lien « album »/« playlist » (404 si hors partage) |

Les liens expirés sont purgés à la lecture ; le reset usine les supprime (stockés dans
la bibliothèque). Boutons « Partager » : barre de lecture (piste
en cours), fiche album, détail de playlist ; gestion dans Réglages > Partage.

## API Subsonic (serveur, v1 lecture seule — #79)

`GET|POST /rest/{méthode}[.view]` — réponses JSON `{"subsonic-response": {"status":"ok","version":"1.16.1", …}}`
(paramètre `f=json` ; erreurs applicatives en HTTP 200 + `status:"failed"`). Authentification
acceptée mais ignorée en v1 (`u`/`p`/`t`+`s`). Méthodes : `ping`, `getLicense`,
`getMusicFolders`, `getScanStatus`, `getGenres`, `getArtists`, `getArtist`, `getAlbumList`,
`getAlbumList2` (types `alphabeticalByName`, `alphabeticalByArtist`, `byGenre`, `recent`,
`random`), `getAlbum`, `getSong`, `search3`, `getSongsByGenre`, `getPlaylists`, `getPlaylist`,
`getNowPlaying`, `getCoverArt?id=<track_id>` (JPEG), `stream?id=<track_id>` (binaire, `Range`
supporté → 206). L'écriture (scrobble, star, playlists) est refusée en v1.

```bash
curl 'localhost:3000/rest/ping.view?f=json&u=moi&p=secret'
curl 'localhost:3000/rest/search3.view?f=json&query=daft&songCount=10'
curl -o track.flac 'localhost:3000/rest/stream.view?f=json&id=<track_id>'
```

## Serveur MPD (protocole ligne, port dédié — #80)

`TCP 0.0.0.0:6600` (config `mpd_port`, `0` = désactivé) — sous-ensemble du protocole
MPD 0.24 pour clients tiers (Cantata, Mpdroid, MALP, mconnectHD…) : salutation
`OK MPD 0.24.0`, une commande par ligne (64 Kio max par ligne, la connexion est fermée au-delà), réponse en paires `clé: valeur` terminée
par `OK` (ou `ACK [code@0] {cmd} msg`). Lorsque `system.access_token` est configuré,
chaque connexion TCP doit s'authentifier avec `password <token>` avant toute commande autre que `password` et `close` (`ACK [4@0]` sans authentification, `ACK [3@0]` si mot de passe invalide). Commandes : `password`, `ping`, `close`, `commands`,
`notcommands`, `tagtypes`, `urlhandlers`, `status`, `currentsong`, `stats`,
`play [pos]`, `playid`, `pause [0|1]`, `stop`, `next`, `previous`, `seek`, `seekid`,
`seekcur` (`+5`/`-5` relatifs — Home Assistant / Music Assistant, #110), `setvol`,
`volume`, `repeat`, `random`, `single`, `consume`, `clear`, `add`, `addid`,
`delete`, `deleteid`, `move`, `moveid`, `playlistinfo`, `plchanges`, `listplaylists`,
`listplaylist`, `listplaylistinfo`, `playlistlength`, `load`, `save`, `rm`, `rename`,
`playlistadd`, `searchaddpl`, `playlistdelete`, `playlistmove`, `playlistclear`,
`albumart`, `readpicture`, `binarylimit`, `lsinfo`, `list`, `find`, `search`,
`outputs`, `enableoutput`, `disableoutput`, `toggleoutput`, `idle`, `noidle`
(`idle` attend un changement). La liste complète et les limites sont dans la
[version anglaise](../en/API.md). Voir [Home Assistant & Music Assistant](home-assistant.md).

```bash
printf 'status\nplaylistinfo\nplay 0\n' | nc <ip> 6600
```

## WebSocket `/ws`

Connexion upgrade → l'UI reçoit immédiatement `{"type":"state","payload":{...}}`,
puis à chaque changement :

```json
{"type": "state",  "payload": { /* PlayerState */ }}
{"type": "queue",  "payload": [ /* Track[] */ ]}
{"type": "error",  "payload": {"message": "..."}}
{"type": "scan",   "payload": { /* ScanStatus */ }}
```

## Exemples

```bash
# jouer un fichier du NAS
curl -X POST localhost:3000/api/player/play -d '{"uri":"src://<source_id>/Flac/album/track01.flac"}' -H 'Content-Type: application/json'

# régler le volume
curl -X POST localhost:3000/api/player/volume -d '{"volume": 65}' -H 'Content-Type: application/json'

# ajouter un NAS
curl -X POST localhost:3000/api/sources -H 'Content-Type: application/json' -d \
  '{"name":"NAS","kind":"smb","host":"192.168.1.10","share":"music","user":"u","password":"p","base_path":""}'
```
