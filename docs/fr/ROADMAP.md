# Roadmap — Auris

Jalons GitHub (milestones) + board kanban : https://github.com/users/mjcc30/projects/2

## Livraisons — ordre chronologique (du plus ancien au plus récent)

Historique réel de ce qui a été livré (commit + ticket), pour s'y retrouver.

- **24/11** — `7223ad3` fondations + moteur Auris (workspace Rust, lecture PCM/DSD, API web, UI embarquée, MAJ auto) · `cbe1ba0` sources multiples (USB/SMB/local/radio), arborescence, import/export ZIP, playlists (#4, #5) · `4f076af` UI façon Nova conforme à la charte graphique + édition des sources
- **25/11** — `26c8e96` menu Réglages façon Volumio Nova (v0.5, #18) · `92c069b` « Jouer ici » : le navigateur devient la sortie audio (#19) · `8fa6717` liens de partage publics `/share/<token>` · `8d738ca` sleep timer + réveil + EQ 10 bandes · `1221c75` DAC à chaud, « Jouer ici » sans DAC, pochettes Parcourir, recherche globale, page artiste · `2183516` spec parité Volumio 4.245 → tickets #34–#46 · `e365358` panneau « lecture en cours » (Pochette / Infos / Paroles) · `30c0346` repli ffmpeg (Opus, WMA, APE, TTA…) + WavPack/CAF
- **26/11** — `5938a4b` + `c76a7fb` DoP transparent + WASAPI exclusif bit-perfect (Windows) · `40750fe` Parcourir façon Volumio (clic simple, menu ⋮, lecture récursive) · `98cff98` radios web : lecture infinie, favoris, métadonnées ICY (#36) · `b3f6092` onglet Radios façon Volumio, tuiles + radio-browser.info (#67)
- **27/11** — `a72ccec` accueil façon Nova (rails, facettes, page artiste enrichie #41) · `8e9cb54` i18n + packs communautaires thèmes/langues · `e07af3b` favoris (#68) · `c6d3aff` historique d'écoute (#69) · `a9d3359` épinglage « Pin anything » (#70) · `8287980` recherche groupée façon Nova (#71) · `884e4a9` presets d'accent + thème clair (#72) · `c1cee1d` crédits album étendus (#73) · `0d17ecd` stats bibliothèque (#74) · `4ac73e9` Signal path façon Roon (#77) · `31fcd2b` API REST v1 façon Volumio `/api/v1` (#76) · `d9c415c` source line-in (#75) · `100a3f5` radios éditoriales + radio d'artiste (#78) · `22536cf` packs communautaires dans l'UI · `21c15d4` podcasts RSS/iTunes (#81) · `e131a3d` super recherche sémantique multi-sources (#38) · `824af19` affichage HDMI « de loin » (#42) · `e12c47c` page Réglages→Réseau (#44) · `465e057` multiroom / regroupement LAN (#23) · `eccecf7` Auris annonce comme enceinte DLNA (#35) · `024f9f0` source UPnP/DLNA complète (#11) · `7804f49` Last.fm + fiche MusicBrainz (#26) · `436e903` crossfade + gapless preload (#37) · `6bf9aab` normalisation loudness R128 (#37) · `c267574` sauvegarde/restauration config ZIP + WebDAV (#40) · `5fbaf49` plugins communautaires v1 (#8) · `5de16bb` rip CD via whipper (#27) · `6cba834` Spotify Connect via librespot (#24) · `31a0c0e` + `50c388a` sources Qobuz + Tidal (#25) · `032458b` compat socket.io Volumio (#45) · `68ed582` packaging clé en main (.deb/.rpm/brew/winget/Inno/flatpak/nix) + images disque (#12, #46) · `dafcb22` pont CamillaDSP (#82) · `65668bb` sources Internet Archive + extraits Deezer (#84, #85) · `be51a95` API Subsonic `/rest` (#79) · `73bacab` serveur MPD port 6600 (#80) · `87dfcf8` source Jamendo CC (#86) · `895ef5c` source YouTube via yt-dlp (#87)
- **28/11** — `09e18b2` enregistrement radio façon K7, découpe auto par titre ICY (#101) · `888ce1a` page artiste façon Roon : MusicBrainz + Wikipedia + galerie (#102) · `bbbb689` OpenSubsonic étendu : scrobble, star, getStarred2, getRandomSongs (#103) · `ee339f3` comparatif FR « alternatives à Volumio/moOde/Navidrome/Roon » + README SEO (#104) · `e0e2d3b` Instant Mix depuis un morceau/album/artiste (#105) · `067b282` workflow « morceau d'abord » : menu ⋮ par piste, file auto, playlists réordonnables (#106) · `629e39d` PWA hors-ligne : pochettes SWR, état en cache, bannière offline (#107) · `3d69e94` scrobbling ListenBrainz auto-hébergé + stats d'écoute par période (#108) · `98a6e5f` image Docker officielle GHCR + CasaOS + Yunohost (#109) · `9b46a46` serveur MPD pour Home Assistant / Music Assistant + doc (#110) · `cf93957` SEO : positionnement du nom « auris » (#111) · `52cf6de` accessibilité WCAG + audit i18n (#112) · `68d97e3` PWA installable + Media Session complet (#95) · `7edf262` boutons GPIO + télécommande IR lircd (#43)

## v0.1.0 — MVP (31/12/2026)

Binaire unique, lecture locale PCM, UI web embarquée style Spotify,
API REST v1 + WS, CLI, CI complète (fmt/clippy/tests/couverture/commits).
*Sortie : `cargo build --release` produit un binaire fonctionnel sur 5 cibles.*

## v0.2.0 — NAS & bibliothèque (31/01/2027)

Sources SMB/UPnP/HTTP, scan + index + recherche + pochettes,
gestion des sources dans l'UI.
*Sortie : lecture depuis un NAS Synology/QNAP sans configuration manuelle avancée.*

## v0.3.0 — Audio audiophile (28/02/2027)

DSD64–256 via DoP, gapless, sélection DAC, badges qualité.
*Sortie : DSD256 lu bit-perfect sur un DAC compatible DoP.*

## v0.4.0 — Plugins communautaires v1 (31/03/2027)

Manifeste + protocole JSON-RPC stdio, registre `auris-plugins`, UI de gestion,
SDK Rust + exemples Python/Go.
*Sortie : un plugin tiers installé et fonctionnel en < 5 min.*

## v1.0.0 — Stable (30/04/2027)

Mise à jour depuis l'interface web, install clé en main (install.sh RPi/systemd, brew,
winget), site vitrine + doc sur GitHub Pages (domaine auris.audio), token d'accès
optionnel, i18n fr/en, accessibilité AA auditée.
Aussi ce qui reste des « should fix » de l'audit du 15/12/2026
(`PONYTAIL_AUDIT.md`) : verrous empoisonnés dans `auris-web` (#612, #614), découpe
d'`auris-web` (#619-#623) et éléments `pub` inutilisés (#624). #608-#611, #613 et
#615-#618 sont faits. Les releases `v*` publiées et le canal de mise à jour
`stable` n'attendent pas la 1.0 : ils arrivent avec la
[v0.9.1](#v091-correctifs-et-canal-stable).
*Sortie : 1.0 publique, annonces, paquets officiels.*

## v0.5.0 — Réglages façon Nova (30/06/2027)

Parité avec le menu **Réglages** de Volumio Nova, implémentée en propre :

- **Playback** : courbe de volume (logarithmique/naturelle), volume max, mode de
  volume (logiciel / matériel / bit-perfect désactivé), resampling (off par défaut,
  option soxr), mode DSD (DoP / PCM), gapless on/off, contrôle de mixer ALSA.
- **Apparence** : thème sombre / clair / système, couleur d'accent, fond d'écran,
  langue fr/en, « display mode » HDMI (pochette + heure lisibles de loin).
- **Réseau** : nom d'hôte, IP fixe (Linux), mode hotspot WiFi (Linux), proxy.
- **Système** : nom de l'appareil, mise à jour (déjà fait), redémarrer / éteindre,
  logs téléchargeables, réinitialisation usine, usage stockage, fuseau horaire.
- **Sources** : les toggles de la page Sources de Nova (métadonnées, CD rip,
  entrées numériques, Connect) — les sources elles-mêmes sont déjà là.
- Page Réglages avec **recherche de réglage** (comme Nova : taper « volume » →
  le réglage direct).

*Sortie : menu Réglages complet, persisté, cherchable.*

## v0.6.0 — Équivalents ouverts des fonctions Premium (31/08/2027)

Contrainte AGPL : pas de DRM ni d'API sous licence — uniquement des protocoles
ouverts ou des intégrations communautaires avec compte utilisateur :

- **« Jouer ici » (fait)** : pseudo-sortie « Navigateur » — PCM f32 décodé streamé en
  binaire sur `/ws/audio`, lu en WebAudio côté UI ; popup façon Manifest
  (Jouer ici / Regroupement / Caster / Autres dispositifs).
- **Liens de partage (faits)** : `POST /api/shares` crée un lien public
  `/share/<token>` (piste / album / playlist) avec mini-page HTML + flux audio
  (`/share/<token>/stream[/<track_id>]`), révocation et expiration ; boutons
  « Partager » (barre de lecture, album, playlist) + gestion dans Réglages > Partage.
- Plugins « 1st party » : Last.fm (scrobble + « j'aime »), Spotify Connect
  (librespot, MIT), AirPlay, Roon Ready (RAAT), Chromecast, Tidal/Qobuz via leurs
  API publiques communautaires (abonnement requis côté utilisateur).
- Multiroom synchronisé (style SnapCast) entre plusieurs instances Auris.
- « Super search » : recherche simultanée dans toutes les sources + services.
- Lecture infinie des radios, sauvegarde/restauration de la config (ZIP local ou WebDAV).
- CD ripping (via `whipper`/AccurateRip sur Linux), crédits/métadonnées (MusicBrainz).
- **Sleep timer / réveil + égaliseur (faits)** : minuterie one-shot (pause auto),
  réveil « HH:MM » heure locale, `GET /api/alarms` ; EQ 10 bandes biquads RBJ appliqués
  à chaud (DAC + navigateur), réglages dans `playback.sleep_timer` / `playback.wake_time`
  / `playback.eq`.

*Sortie : un écosystème de plugins fonctionnel + multiroom de base.*

## v0.7.0 — Podcasts & éditorial (taguée)

- Abonnements podcasts (RSS), épisodes, lecture dans la file, page dédiée.
- Radios web : lecture infinie, recherche, favoris.
- API REST v1 façon Volumio (`/api/v1/*`, #76) pour apps tierces.

## v0.8.0 — Sources gratuites sans compte (taguée)

- **Internet Archive** (#84) : populaires, ajouts récents, recherche, lecture directe.
- **Deezer extraits 30 s** (#85) : chart + recherche via API keyless.
- Auto-ajout des deux sources dans les nouvelles installations.

## v0.9.0 — Beta sûre : sécurité, données, audio temps réel (taguée)

**Politique de version** : la **v0.9.0 est la release
beta** (milestone GitHub « v0.9.0 - Beta sûre ») qui embarque les correctifs de
sécurité, de perte de données et d'audio temps réel de l'audit du 15/12/2026 ; les
versions `v0.9.x`, comme la v0.9.1, la corrigent ;
la **v1.0.0 est réservée à la vérification finale après les tests beta** (tag posé
uniquement quand tout est validé).

**Taguée le 2026-12-19** : la milestone s'est fermée avec 113 issues et aucune ouverte ;
voir les [notes de version 0.9.0](RELEASE-NOTES-0.9.0.md).

Livré dans cette beta :

- **API Subsonic serveur v1 lecture seule** (#79) sur `/rest/*` : ping, artists,
  albums, search3, playlists, coverArt, stream (Range/206). Depuis la v0.9.1, essayée avec
  Symfonium, Tempus, Chora et Outro ; les autres apps devraient fonctionner, non essayé.
- **Serveur MPD v1** (#80) sur port TCP dédié (`mpd_port`, défaut 6600) : ~40 commandes
  (play/pause/stop/seek/setvol/playlistinfo/add/lsinfo/search/outputs…). Depuis la v0.9.1,
  essayé avec M.A.L.P. ; les autres apps devraient fonctionner, non essayé.
- **Source Jamendo** (#86) `kind = "jamendo"` : musique Creative Commons en lecture
  complète via l'API v3.0 (`client_id` perso gratuit, developer.jamendo.com) —
  recherche + populaires du mois ; sans `client_id` la source reste désactivée
  avec un message clair. Ajoutée désactivée par défaut, onglet « Jamendo (CC) »
  dans le formulaire de source.
- **Source YouTube via yt-dlp** (#87) `kind = "youtube"` : tendances + recherche
  `ytsearch:` + lecture audio `bestaudio`, sans compte Google (contenu public).
  Binaire `yt-dlp` résolu via `AURIS_YTDLP` puis le PATH ; message clair s'il
  manque. Auto-ajoutée activée ; Auris récupère `yt-dlp` à la première utilisation de YouTube.
- **API socket.io Volumio v1.7.4** (#45) : compat Engine.IO v3 EIO=3 (polling +
  websocket) — getState/getQueue/play/seek/setVolume/repeat/shuffle/queue… et push
  `pushState`/`pushQueue` ; vérifiée en live.
- **Pont CamillaDSP** (#82) : sonde et pilote une instance CamillaDSP via son
  websocket (`GetVersion`/`GetStatus`/`GetConfigNames`/`SetConfigName`) ; délègue
  le traitement (FIR/convolution) en routant le flux vers le périphérique de
  capture (mode loopback) ou un FIFO (mode pipe, PCM f32le), avec repli sur le
  DSP interne si l'instance est injoignable. UI : carte « CamillaDSP » dans
  Réglages (mode, URL ws, capture, sélecteur de profil, statut) + étage DSP dans
  le Signal Path. API : `/api/camilla/status|profile|refresh`.
- **Packaging clé en main complet** (#12) : `install.sh`/`uninstall.sh` (RPi + systemd),
  paquets `.deb` (amd64/arm64) et `.rpm` (x86_64/aarch64) publiés à chaque release avec
  `checksums.txt` et `.sha256`, signature GPG optionnelle (secrets), formule Homebrew
  (`packaging/brew/auris.rb` + tap `mjcc30/homebrew-auris`), manifeste winget
  (`packaging/winget/mjcc30.Auris.yaml` → PR `microsoft/winget-pkgs`), installeur Windows
  `.exe` (Inno Setup), bundle Flatpak, flake Nix, scripts de mise à jour auto
  (`update-formula.py`, `update-manifest.py`, `update-spec.py`, `update-iss.py`,
  `update-flatpak.py`, `update-nix.py`), lint `packaging/lint.py` en CI.
- **Images disque prêtes à flasher** (#46) : `packaging/image/build-image.sh` + workflow
  `image.yml` — validé en CI (run du 27/11/2026) : `auris-pc-v0.8.0.img.xz` (Debian x86_64
  bootable) et `auris-rpi-v0.8.0.img.xz` (Raspberry Pi OS Lite arm64, ssh au 1er boot),
  publiés avec `.sha256` sur la release.
- À part : **plugin YouTube Music (compte Google + cookies)** dans un repo plugin
  séparé (catégorie `source`, manifeste `auris-plugin.toml`) — voir issue dédiée.

Périmètre livré par la milestone (v0.9.0, replanifié le 15/12/2026 d'après
`PONYTAIL_AUDIT.md`), dans cet ordre :

1. **Sécurité et distribution** : approbation humaine avant publication du
   nightly (#593), plus de `cmd /C` (#591), plus de CORS permissif ni de
   secrets dans `GET /api/settings` (#588), workflow `pr-screenshots` sûr et
   actions épinglées par SHA (#592), mot de passe et limite de ligne MPD
   (#602), mises à jour signées (#530).
2. **Aucune perte de données** : écriture atomique de `config.toml` (#596) et
   des fichiers de données (#600), réveil qui ne sonne que dans sa minute
   (#601), underruns non comptés comme lecture (#607), `request_sig` Qobuz
   (#580), shuffle/repeat (#562), cache des flux Archive.org (#578).
3. **Chemin audio temps réel** : une seule fonction DSP (#618), puis ni verrou,
   ni panique, ni allocation dans le callback (#603), verrous empoisonnés
   tolérés dans le lecteur (#613).

Les fonctionnalités de l'ancien milestone « tout le backlog restant » passent
en v1.1-v1.3 ci-dessous. #28 est fermée (Chromecast livré dans !532,
AirPlay/RAAT dans #533).
Voir l'historique chronologique en haut de cette page pour ce qui est déjà livré.

## v0.9.1 — Correctifs et canal stable

Des correctifs sur la beta, listés dans le [journal des versions](CHANGELOG.md) (en
anglais). Elle ramène les releases GitHub avec leurs paquets (`.deb`, `.rpm`, Flatpak,
installeur Windows, binaires seuls), que suit le canal de mise à jour `stable`. Les
releases v0.6.0 à v0.8.0 ont été retirées le 06/12/2026 (#285), et la v0.9.0 n'a été
publiée qu'en image Docker.

## v0.9.2 — Correctifs

Des correctifs, listés dans le [journal des versions](CHANGELOG.md) (en anglais) : la
bibliothèque sous SQLite (#1166), la mise à jour depuis les Réglages des installations
système Linux (#984), le Bluetooth sous Linux (#1107), les radios web en HLS (#1145) et
les pages sur téléphone (#1133).

## v0.9.3 — Correctifs

Les programmes ARM démarrent sur Debian 12 et Raspberry Pi OS 12 (#1223) ; voir le
[journal des versions](CHANGELOG.md) (en anglais).

## Post-v1.0.0 — feuille de route (2027 S2)

Ordonnancement WSJF (valeur utilisateur + risque réduit) / (effort dev + coût
CI), issues les plus anciennes d'abord. Chaque palier a un critère de sortie.
Sources d'idées : l'audit Readest du 13/12/2026 (readest/readest — AGPL-3.0 des
deux côtés, réutilisation de code OK avec attribution ; voir issues #528-#531),
le backlog ouvert (#24, #28, #163, #219, #220, #403) et la spec de parité Volumio.

### v1.1.0 — Livres audio & recherche (2027-06-30)

- **Livres audio — source Audiobookshelf + OPDS audio** (#528) : chapitres en
  pistes, reprise, streaming Range/206 direct vers l'origine, TLS self-signed
  opt-in par source (port de `services/audiobookshelf/`,
  `services/opds/audioStream.ts`, `services/audiobook/mapping.ts` chez Readest).
- **Recherche plein texte FTS (SQLite) + fold diacritiques + bench** (#529) :
  remplace la recherche custom sled dans `auris-library` (port de
  `librarySearchIndex.ts` + `utils/containsSearch.ts` + `bench/`).
- **Bibliothèque et lecture** : éditeur de tags (#569), import/export
  m3u/m3u8 (#570), vitesse de lecture (#564), balance gauche/droite (#565),
  signets intra-piste (#571), mesure des temps de chargement et latence (#584,
  #585, #586). Les mises à jour signées (#530) passent en v0.9.0.
- La sortie Bluetooth #34 est mergée (`96d13f9`, PR !527).

*Sortie : un livre audio d'un serveur Audiobookshelf auto-hébergé se lit
chapitre par chapitre avec reprise ; recherche < 100 ms sur 100 000 pistes,
insensible aux accents.*

### v1.2.0 — Écoute connectée (2027-09-30)

- **Synchro cross-device en CRDT via WebDAV/S3** (#531) : queue, playlists,
  position de lecture et réglages convergent entre instances Auris ;
  **handoff de lecture** entre appareils (alimente #24).
- **Cast avec Range/206** (#28) : le renderer DLNA sert des plages d'octets
  (port du pattern `media_proxy.rs` de Readest : secret par launch + allowlist
  d'origines, anti-SSRF) ; **AirPlay/RAAT** reste (Chromecast livré dans !532).
- **Spotify Connect** (#24) finalisé au-dessus du handoff ; matching façon
  Spotube (#582) ; sortie AirPlay/RAAT (#533) ; pause quand le casque ou le
  Bluetooth se déconnecte (#568).
- **LocalSend** : transfert LAN entre appareils Auris ou depuis un téléphone
  (crate Rust `localsend` épinglé chez Readest).
- Perf : vignettes de pochettes côté serveur + cache (port de
  `cover_thumbnail.rs` + `opds/cover.ts`), scan incrémental par mtime
  (`dir_scanner.rs`).

*Sortie : deux instances Auris convergent sur la même queue après éditions
concurrentes ; le handoff reprend à la position exacte ; un Chromecast peut
seeker.*

### v1.3.0 — Mobile, voiture & communauté (2027-12-31)

- **App compagnon mobile (Tauri v2 Android/iOS)** : télécommande + endpoint de
  sortie ; **Android Auto / CarPlay** (playbook mobile de Readest : SAF
  all-files access, `carPlaySession.ts`) ; sign-in-with-Apple + IAP pour la
  distribution store.
- **Paroles synchronisées v2 (TTML/SMIL) + surlignage mot à mot** pour le
  karaoké (port de `parseSmil.ts` + `NarrationClock`) ; Auris est LRC-only.
- **Mode voiture** (#567) comme vue télécommande, visualiseurs audio (#566).
- **Hub communauté** (#403) : nav « Communauté » façon Obsidian
  (modules / plugins / thèmes).
- **Media Session v2** sur le PWA web (métadonnées + contrôles écran de
  verrouillage, `libs/mediaSession.ts`).

*Sortie : Auris pilotable depuis un téléphone ; Android Auto affiche la
  bibliothèque ; le karaoké surligne mot à mot sur des paroles TTML.*

### Points permanents (non versionnés)

- **#163** miroir GitLab + runners auto-hébergés — actions owner-side en
  attente (PAT write_repository, unprotect `main` sur le miroir).
- **#219 / #220** gouvernance + stratégie de licence — bloqués sur des
  décisions de financement.
- Idées conservées de l'ancienne liste « Au-delà » : DSD natif en ASIO Windows
  (ALSA fait, #756), redémarrage auto après update, plugins UI bac à sable, EQ via plugin.

Politique de versionnage après v1.0.0 : une release mineure ship quand son
critère de sortie est atteint (pas de pression de date) ; les correctifs de
sécurité (updater, auth) partent immédiatement en patch — classe Expedite
(AGENTS.md).
