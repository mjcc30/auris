# Home Assistant & Music Assistant (#110)

Auris expose un **serveur MPD** (protocole ligne, `TCP 0.0.0.0:6600` par défaut,
config `mpd_port` / `AURIS_MPD_PORT`, `0` = désactivé). Home Assistant et Music
Assistant consomment nativement ce protocole : aucune extension à installer côté
Auris, il suffit d'activer le port et de déclarer le serveur chez le client.

## Home Assistant (intégration MPD intégrée)

```yaml
# configuration.yaml
media_player:
  - platform: mpd
    host: <ip-de-auris>
    port: 6600
    name: Auris
```

Puis redémarrer HA. L'entité `media_player.auris` expose :

| Fonction HA | Commande MPD utilisée | Statut |
|---|---|---|
| lecture / pause / stop | `play`, `pause`, `stop` | OK |
| suivant / précédent | `next`, `previous` | OK |
| volume (0–100) | `setvol` | OK |
| seek | `seek` | OK |
| morceau en cours (titre, artiste, album, durée, position) | `currentsong`, `status` | OK |
| file d'attente | `playlistinfo` | OK |
| jouer un média (`play_media`, uri `src://...` ou chemin) | `clear` + `add` + `play` | OK |
| parcourir la bibliothèque | `lsinfo`, `listplaylists`, `listplaylistinfo`, `find` | OK |

> HA ne sait pas basculer la sortie via MPD : pour choisir la sortie active
> (DAC local vs « Jouer ici » dans le navigateur), utiliser Music Assistant
> (ci-dessous) ou l'UI Auris.

## Music Assistant (provider MPD)

Music Assistant consomme le même serveur MPD et va plus loin (sélection de
sortie, pochettes, file d'attente avancée) :

1. **Settings → Providers → Add provider → MPD**
2. `host: <ip-de-auris>`, `port: 6600`
3. Le player apparaît dans MA avec lecture/pause/volume/seek, morceau en cours,
   playlists MPD (`listplaylists`/`load`) et **sorties** (`outputs` :
   `0` = DAC local, `1` = navigateur — `enableoutput`/`toggleoutput`).

Commandes utilisées par MA et supportées : `status`, `currentsong`,
`playlistinfo`, `play`, `pause`, `stop`, `next`, `previous`, `seekcur`
(absolu ou relatif `+5`/`-5`), `setvol`, `clear`, `add`, `move`/`moveid`,
`load`, `outputs`, `enableoutput`, `disableoutput`, `toggleoutput`.

## Sécurité

- Sans `system.access_token`, le port MPD écoute sur `0.0.0.0:6600` sans authentification : **ne l'exposez pas sur Internet**. Limitez-le au LAN
  (pare-feu) ou passez-le en `127.0.0.1` derrière un tunnel/VPN.
- Quand `system.access_token` est configuré, chaque connexion MPD exige `password <token>` (renseignez `password:` dans Home Assistant ou dans Music Assistant).
- En conteneur (Docker, #109) : publiez le port en local uniquement
  (`ports: ["127.0.0.1:6600:6600"]`) ou laissez HA/MA passer par le réseau
  interne Docker.

## Dépannage

```bash
printf 'status\ncurrentsong\noutputs\n' | nc <ip-de-auris> 6600
# doit répondre des paires clé: valeur terminées par OK, salutation « OK MPD 0.24.0 »
```

- `ACK [5@0] {commande}` = commande inconnue (mettez Auris à jour).
- `ACK [50@0]` = index/id inconnu dans la file.
- Si HA ne voit rien : vérifier que `mpd_port` n'est pas à `0`, et que le
  pare-feu laisse passer le 6600 entre HA et Auris.
