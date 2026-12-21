# Sources, arborescence & import/export

Auris lit (et écrit) depuis plusieurs types de sources, toutes navigables
depuis l'onglet **Parcourir** de l'UI.

## Types de sources

| Kind | Champs | Lecture | Écriture (copie vers) |
|---|---|---|---|
| `local` | `path` (dossier local, ex. NTFS monté) | oui | oui |
| `usb` | `path` (clé/disque amovible) | oui | oui |
| `smb` | `host`, `share`, `user`, `password`, `base_path?` (NAS) | oui | oui |
| `http` | `base_url?` (m3u/m3u8 ou fichier direct) | oui | non |
| `upnp` | `url` (serveur DLNA découvert) | oui | non |
| `radio` | `url` (flux webradio) | oui | non |
| `archive` | — (Internet Archive, audio libre, sans compte — #84) | oui | non |
| `deezer` | — (extraits 30 s, API publique keyless — #85) | oui (30 s) | non |
| `jamendo` | `client_id?` (gratuit, developer.jamendo.com — #86) | oui (CC) | non |
| `youtube` | — (binaire `yt-dlp` : env `AURIS_YTDLP` ou PATH — #87) | oui (bestaudio) | non |
| `qobuz` / `tidal` | credentials perso (#25) | oui | non |
| `linein` | `device?` (entrée audio live — #75) | oui | non |

- **USB** : bouton « Détecter les disques USB » (`GET /api/usb/devices`) liste
  les montages amovibles connus de l'OS (`/media`, `/run/media`, `/mnt` sous
  Linux, `/Volumes` sous macOS, lettres de lecteur sous Windows hors disque
  système). On peut aussi saisir le chemin à la main.
- Les sources sont **persistées** dans `<data-dir>/config.toml` à chaque
  ajout/suppression/activation (`POST`/`DELETE`/`PATCH /api/sources`).
- Un `id` en double est refusé (HTTP 400).
- **SMB / NAS** : laisser `user` vide = connexion « invité » (guest), souvent en
  lecture seule. Si le NAS répond « session guest » alors que vous avez saisi un
  utilisateur, c'est que le couple utilisateur/mot de passe est refusé
  (`map to guest = bad user` côté Samba) : vérifiez le compte sur le NAS, que le
  service SMB est actif et que le port 445 est ouvert
  (`Test-NetConnection 192.0.2.129 -Port 445` sous Windows). Le partage doit
  aussi accorder les droits à l'utilisateur dans ses permissions.

## Santé des sources (pastilles)

Chaque source a une pastille dans la barre latérale et dans la vue **Sources** :

- **verte** = OK (sonde réussie ; la latence s'affiche au survol, ex. « OK 87 ms »)
- **ambre** = lente (sonde réussie mais > 2 s)
- **rouge** = HS / indisponible (survol = détail de l'erreur, ex. « connexion refusée »)
- **grise** = jamais testée ; atténuée si la source est désactivée

La sonde est lancée automatiquement à l'ajout d'une source et au clic sur le
cœur « Tester la source » dans la vue Sources. L'état est persisté dans
`<data_dir>/source_health.json` et exposé via `GET /api/sources/health`.

## Guide pas à pas : ajouter et utiliser une source

Toutes les sources s'ajoutent depuis **Sources → « Ajouter une source »**
(onglets en haut de la modale ; le bouton affiche « Ajout en cours… » pendant
la validation, et l'erreur éventuelle s'affiche dans la modale).

![Modale d'ajout de source](../assets/screenshot-sources-add-modal.png)

### Dossier local / clé USB
Onglet **Dossier local** (ou **USB** + « Détecter les disques USB ») → chemin
du dossier → nom → « Ajouter la source ».

### NAS (SMB/CIFS)
Onglet **NAS (SMB/CIFS)** : adresse IP du NAS, nom du partage, puis
utilisateur / mot de passe (laisser vide = accès invité, souvent lecture seule).
Voir les conseils réseau ci-dessous (port 445, `map to guest = bad user`…).

### Radio, URL HTTP, UPnP/DLNA, Line-in
- **Radio** : URL du flux (fichier m3u direct ou page dont on extrait le flux).
- **URL HTTP** : URL de base facultative (m3u/m3u8 ou fichier direct).
- **UPnP/DLNA** : découverte SSDP automatique (bouton actualiser dans la barre
  latérale, section « Serveurs UPnP ») ou URL de description manuelle
  (`http://<ip>:<port>/desc.xml`).
- **Line-in** : entrée audio live (Line-in, optique, HDMI eARC, boucle
  « Stereo Mix »/VB-Cable sous Windows) jouée en direct, badge « EN DIRECT ».

### Internet Archive (archive.org) — musique gratuite, sans compte
Onglet **Internet Archive** : aucun champ à remplir. Dans **Parcourir**, la
racine propose **Populaires / Ajouts récents / Recherche** ; chaque item est un
dossier listant ses fichiers audio, jouables un par un (HTTP seekable).
Recherche : barre de recherche globale en haut de la fenêtre → résultats
« Sources externes », ou chemin `search/<requête>` dans Parcourir.
Téléchargement : menu contextuel (clic droit) sur une piste → **Télécharger**
(copie vers le dossier « Téléchargements » d'une source locale, puis rescan) ou
**Télécharger (ZIP)**.

### Deezer — titres complets par correspondance, sans compte ni clé
Onglet **Deezer (30 s)** : aucun champ. La racine = top du chart mondial ;
la recherche se fait via la barre de recherche globale (résultats « Sources
externes »). La lecture cherche une copie complète du titre sur les sources
de streaming, comme pour un titre Spotify (titre, artistes, durée ; ordre de
*Sources → ordre de lecture*, #666), et joue l'extrait MP3 de 30 s
(`preview`) de l'API publique `api.deezer.com` si aucune copie fiable n'est
trouvée. Aucun DRM Deezer n'est contourné et aucun compte n'est requis.
L'ajout peut sembler « long » : une sonde réseau est lancée immédiatement
(pastille de santé), et la première lecture attend la réponse de l'API et la
recherche. Le titre affiché (« Artiste — Titre ») vient des métadonnées
Deezer.

### Jamendo (Creative Commons)
Musique CC complète. Onglet **Jamendo (CC)** + un `client_id` gratuit : sur
https://developer.jamendo.com, créez une **application** (gratuite) qui fournit
le `client_id`. Le `client_secret` n'est **pas** requis — l'API est publique en
lecture seule — et un simple compte www.jamendo.com ne suffit **pas**.

### YouTube (via le binaire `yt-dlp`)
1. **Installer `yt-dlp`** : `winget install yt-dlp` (Windows), `brew install yt-dlp`
   (macOS), `pipx install yt-dlp` (Linux), ou téléchargez le binaire
   `yt-dlp.exe` / `yt-dlp` sur https://github.com/yt-dlp/yt-dlp/releases.
2. **Si le binaire n'est pas sur le PATH** : définissez la variable
   d'environnement `AURIS_YTDLP` (ex. `AURIS_YTDLP=C:\Tools\yt-dlp.exe` sous
   Windows, `export AURIS_YTDLP=/usr/local/bin/yt-dlp` sous Linux/macOS) puis
   redémarrez Auris.
3. **Ajouter la source** : Sources → onglet **YouTube (yt-dlp)** → nom →
   « Ajouter la source ». Si le binaire est introuvable, l'erreur s'affiche dans
   la modale (« binaire yt-dlp introuvable — installez-le ou renseignez
   AURIS_YTDLP=… »).
4. **Rechercher** : barre de recherche globale en haut → résultats
   « Sources externes » (recherche `ytsearch:`), ou chemin `search/<requête>`
   dans Parcourir. La racine de la source = tendances YouTube.
5. **Lire** : clic sur un résultat → lecture du flux `bestaudio`.
6. **Télécharger** : menu contextuel sur la piste → **Télécharger** (copie le
   flux audio vers « Téléchargements » d'une source locale, rejouable
   hors-ligne).

### Qobuz / Tidal (comptes personnels)
Onglets **Qobuz** (e-mail + mot de passe + qualité, ou token de session collé
via « Connecter » — #289) et **Tidal** (qualité seule) — voir #25/#290.
**Tidal** se connecte par **redirection OAuth** (bouton « Connecter » sur la
carte de la source, comme Volumio) : aucun identifiant ni token saisi dans
Auris ; les tokens sont stockés uniquement en local (fichier 0600) et
renouvelés automatiquement (refresh token) — si la session expire, la carte
affiche « Session expirée » et le bouton devient « Reconnecter ». La racine de
la source Tidal adopte la navigation du web player tidal.com : racine
**Accueil** (feed v2 aplati + entrée « Activité » du fil social), **Explorer**
(Explorer, Nouveautés, Top, Vidéos recommandées, Toutes les vidéos, Mix,
Hi-Res) et **Ma collection** (Albums, Artistes, Pistes, Vidéos, Mixes,
Playlists — playlists perso et favorites avec leurs dossiers) — #514.
Qualité : Basse (AAC 64) / Haute
(AAC 320) / Lossless (FLAC 16/44,1) / Hi-Res (FLAC 24 bits, MQA) / « La plus
haute possible » (Dolby Atmos inclus quand la piste en a un).

Le flux OAuth de Tidal exige un `client_id` d'app developer.tidal.com
(gratuite) — saisi par source dans le formulaire « Ajouter une source »,
comme Jamendo (#516) ; aucune valeur par défaut n'est embarquée. Enregistrez
la `redirect_uri` loopback (« http://127.0.0.1:9095/callback ») sur cette
app, sinon Tidal renvoie l'erreur 1005 (#512). Après la connexion, Tidal
renvoie le navigateur vers cette adresse : elle n'atteint Auris que si le
navigateur tourne sur la machine d'Auris. Depuis un autre appareil, utilisez
« Coller un token » (#540). Autres champs optionnels de la source `tidal`
(config.toml) : `auth_base`, `token_url` (défaut
`https://auth.tidal.com/v1/oauth2/token`), `oauth_redirect_host` (défaut
`127.0.0.1`), `oauth_port` (port fixe du callback, défaut `9095` ; un port
occupé est une erreur) et `oauth_scope` (défaut `r_usr w_usr`).

#### Qobuz — parité play.qobuz.com (#510)
La racine de la source Qobuz dans **Parcourir** reflète le lecteur web :

- **Découvrir** : sections d'albums (Nouveautés, Meilleures ventes, Les plus
  écoutés, Sélections de la rédaction, Distinctions de la presse,
  Discothèque idéale, Qobuzissims, Album de la semaine), **Sorties suivies**
  (nouveautés des artistes et labels suivis), **Playlists Qobuz**
  (éditoriales, avec filtre par **Tags**).
- **Magazine** : **Stories** (À la une, Actualités, Interviews, Hi-Fi,
  Panoramas, Vidéos, Autres — articles non jouables, avec pochette) et
  **Distinctions de la presse** (albums primés par distinction).
- **Favoris** : bibliothèque perso complète — Albums, Artistes, Pistes,
  Playlists, Labels, Récompenses, Articles.
- **Mes playlists** : playlists du compte, affichées en liste avec
  `position. Artiste — Titre (durée)`, pochette et badge de format Hi-Res
  (les dossiers 100 % audio s'ouvrent d'ailleurs en vue liste, comme
  play.qobuz.com). Les albums, playlists, labels et distinctions ont leur
  pochette (mise en cache 24 h côté backend).
- La recherche globale inclut aussi les articles du magazine.
- **Accueil** : quand une source Qobuz est active, des rails éditoriaux
  apparaissent sous « Vos sources » — Albums du moment, Sélections de la
  rédaction, Magazine — À la une — avec pochettes ; un clic ouvre la section
  dans **Parcourir** (#83).


## Captures d'écran

![Parcourir une source](../assets/screenshot-browse.png)

![Vos sources et leur santé](../assets/screenshot-sources.png)

## Navigation dans l'arborescence

- `GET /api/browse?uri=src://<id>/<dossier>` : contenu d'un dossier
  (`{name, uri, is_dir, is_audio, size, format}`).
- `GET /api/browse/tree?uri=...` : parcours récursif (fichiers audio ; si
  l'URI est un fichier, il se retourne lui-même).
- Lecture d'un dossier entier : `POST /api/player/play {"uri": "src://..."}`
  ou `POST /api/queue/add {"uri": ...}` — le dossier est élargi en file.
- Les URI `src://` acceptent les espaces bruts ou l'encodage percent (`%20`).

## Import / export

- **Copier entre sources** : `POST /api/transfer/copy {"from": "src://nas/1970", "to": "src://cle/import"}`
  → `{files, bytes, dirs, errors}`. Récursif pour les dossiers. Refusé (400)
  si la destination est en lecture seule (radio/HTTP/UPnP) ou si le chemin
  contient `..`.
- **Exporter en ZIP** : `GET /api/export?uri=src://nas/1970&name=1970`
  (fichier, dossier complet avec pochettes, ou album via
  `/api/library/albums/{id}/export`). ZIP « stored » écrit en pure Rust
  (aucune dépendance C), vérifié par `zipfile` côté tests.

## Playlists

`GET/POST /api/playlists`, `GET/DELETE /api/playlists/{id}`,
`POST /api/playlists/{id}/play`. `POST /api/playlists {"name": ...}` sans
`track_ids` sauvegarde la **file d'attente courante** (les pistes hors scan y
sont indexées à la volée pour pouvoir être rejouées).
