# Guides des fonctionnalités — testez pas à pas

Chaque guide indique **où se trouve la fonctionnalité**, **comment la tester pas à pas** et **ce que vous devez observer**. Les captures sont générées par `ui/scripts/screenshots.mjs` (après `npm run build` dans `ui/`, lancer `node ui/scripts/screenshots.mjs` depuis la racine du dépôt) et stockées dans `docs/assets/`. Le script capture aussi `video-first-play.webm` ; le `video-first-play.mp4` commité est sa conversion ffmpeg (servi en premier pour Safari) : `ffmpeg -i docs/assets/video-first-play.webm -an -c:v libx264 -crf 32 -movflags +faststart docs/assets/video-first-play.mp4`. Le flux de mise à jour et l'overlay « Connexion perdue » sont documentés dans [Mises à jour (stable / nightly)](howto-updates.md) ; la vidéo de première lecture est intégrée à [Installation & premier lancement](install.md).

> Prérequis pour la plupart des guides : au moins une source avec de la musique lisible (voir [Sources & import/export](SOURCES.md)) et quelques pistes dans la file d'attente.

## Flow — mix infini perso (#120)

**Où** : le bouton **Flow** dans la barre d'outils de l'accueil ; badge d'état dans la vue File d'attente.

**Test pas à pas** :
1. Mettez en favoris (cœur) quelques morceaux/albums et jouez quelques titres pour remplir votre historique.
2. Sur l'**Accueil**, cliquez sur **Flow** (pastille `ON` tant qu'il est actif — il ne démarre jamais tout seul).
3. Ouvrez la **File d'attente**.

**À observer** : un badge `FLOW` vivant avec un bouton d'arrêt apparaît au-dessus de la file ; la file se régénère toute seule — régénérée toutes les heures depuis vos favoris + votre historique, et les titres sautés sont pénalisés (ils reviennent moins souvent). Cliquez sur ✕ sur le badge pour arrêter. Capture : [screenshot-queue-flow.png](../assets/screenshot-queue-flow.png).

## Automix — fondu enchaîné aligné sur le beat (#121)

**Où** : **Réglages → Lecture → Automix** (interrupteur + durée max du fondu, 0–12 s) ; bascule rapide **Mix auto** dans la barre de la File d'attente.

**Test pas à pas** :
1. Activez **Automix** dans Réglages → Lecture.
2. Mettez deux titres de tempos différents dans la file, puis lancez la lecture.
3. Sautez à ~10 s de la fin du premier titre (ou attendez).

**À observer** : le titre suivant démarre en **fondu enchaîné aligné sur le beat** (BPM des deux pistes) avec un léger tempo-stretch, dans la limite de la durée max réglée. Automix désactivé = lecture inchangée (gapless, aucun fondu). Capture : [screenshot-settings-playback.png](../assets/screenshot-settings-playback.png).

## Mode karaoké « Sing » (#119)

**Où** : **Réglages → Lecture → Karaoké « Sing »** (interrupteur + intensité 0–100 %).

**Test pas à pas** :
1. Activez **Karaoké « Sing »** et réglez l'intensité (ex. 70 %).
2. Jouez un titre stéréo avec une voix lead centrée.

**À observer** : la voix lead (canal central) est atténuée par le **DSP local** ; plus l'intensité est haute, plus la voix baisse. Désactivé = bit-perfect, aucun resampling, le flux n'est pas touché. Capture : [screenshot-settings-playback.png](../assets/screenshot-settings-playback.png).

## Thème Classipod + Cover Flow (#118)

**Où** : **Réglages → Apparence → Thèmes → Classipod** (Activer) ; le carrousel apparaît sur l'**Accueil**.

**Test pas à pas** :
1. Activez le thème **Classipod**.
2. Allez sur l'**Accueil**.

**À observer** : le thème façon iPod s'applique à chaud et un carrousel **Cover Flow** liste vos albums récemment écoutés (cliquez sur une pochette pour ouvrir l'album). Capture : [screenshot-home-classipod.png](../assets/screenshot-home-classipod.png).

## Badge IA (#122)

**Où** : un badge `IA` à côté du titre dans chaque liste de pistes ; **Réglages → Lecture → Skip auto des pistes IA** pour les sauter automatiquement.

**Test pas à pas** :
1. Scannez un dossier contenant un titre dont le nom porte un marqueur explicite — `(AI)`, `[AI]`, `AI generated`, `généré par IA`… (heuristique volontairement conservatrice pour limiter les faux positifs ; les sources cloud peuvent aussi exposer un drapeau explicite).
2. Ouvrez la bibliothèque / la file d'attente.

**À observer** : le titre porte le badge `IA`. Avec **Skip auto des pistes IA** activé, ces pistes sont sautées automatiquement pendant la lecture.

## Honest lossless (#123)

**Où** : le badge de format sur chaque ligne + le bouton **Signal path** dans la barre de lecture.

**Test pas à pas** :
1. Jouez un FLAC 44,1 kHz/16 bits, puis un FLAC 96 kHz/24 bits, puis un DSD64.
2. Cliquez sur **Signal path** dans la barre de lecture.

**À observer** : le débit PCM réel décodé s'affiche — `1411 kbps (FLAC 44.1 kHz/16 bits)`, `4608 kbps (FLAC 96 kHz/24 bits)`, `5645 kbps (DSD64)` — pas un débit marketing ; la modale signal path liste la chaîne réellement appliquée au flux (décodeur → DSP → sortie).

## Discord Rich Presence (#115)

**Où** : **Réglages → Discord**.

**Test pas à pas** :
1. Créez une application sur <https://discord.com/developers/applications> et copiez son Application ID (18–20 chiffres).
2. Dans **Réglages → Discord**, collez l'ID, activez **Rich Presence**, cliquez sur **Test**.

**À observer** : le titre en cours apparaît sur votre profil Discord (« écoute Auris »). Ça passe par l'**IPC local** du client Discord — aucune donnée ne transite par nos serveurs.

## Téléchargements hors-ligne (#116)

**Où** : menu contextuel **⋮** d'un morceau en ligne → **Télécharger hors-ligne** ; progression dans la vue **Téléchargements** (interrogée toutes les 2 s).

**Test pas à pas** :
1. Ouvrez le menu ⋮ d'un morceau d'une source en ligne (aperçu Deezer, YouTube, Internet Archive…).
2. Cliquez sur **Télécharger hors-ligne**, puis ouvrez **Téléchargements**.

**À observer** : le job apparaît avec une barre de progression et les actions pause / reprendre / annuler ; une fois terminé, le fichier est dans le **sous-dossier `Downloads` de votre première source locale active** (supprimer de la liste = supprimer aussi le fichier). Capture : [screenshot-downloads.png](../assets/screenshot-downloads.png).

## Multiroom (#23, #94)

**Où** : la vue **Multiroom** dans la barre latérale.

**Test pas à pas** :
1. Lancez Auris sur une deuxième machine du même réseau local.
2. Dans **Multiroom**, créez un groupe, ajoutez les deux instances, lancez la lecture sur le groupe.

**À observer** : les instances du groupe jouent **synchronisées au sample près** ; vous pouvez régler le volume de chaque instance indépendamment.

Capture : [screenshot-multiroom.png](../assets/screenshot-multiroom.png).

## Source UPnP/DLNA

**Où** : onglet **UPnP/DLNA** de la vue **Sources**.

**Test pas à pas** :
1. Cliquez sur **Découvrir** — les serveurs du LAN sont listés via SSDP.
2. Si le SSDP est bloqué (VLAN, pare-feu), collez à la main l'URL de description du serveur (ex. `http://192.168.1.10:8200/desc.xml`).
3. Ajoutez la source, puis ouvrez-la dans **Parcourir**.

**À observer** : les conteneurs du serveur DLNA apparaissent comme n'importe quelle source (navigation ContentDirectory), avec la pastille de santé sur la vue Sources. Capture : [screenshot-sources.png](../assets/screenshot-sources.png).

## Pont CamillaDSP — convolution / correction de pièce (#82)

**Où** : **Réglages → CamillaDSP — convolution / correction de pièce**.

**Test pas à pas** :
1. Faites tourner une instance CamillaDSP sur la machine (ou joignable sur le LAN).
2. Activez **Pont CamillaDSP**, choisissez le mode de pont — **loopback** (capture ALSA, ex. boucle « camilladsp »), **pipe** (PCM brut f32le dans un FIFO) ou **websocket** (contrôle du profil uniquement, l'audio reste interne) — et réglez l'URL websocket (port 1234 par défaut).
3. Jouez de la musique.

**À observer** : quand une instance CamillaDSP est joignable, Auris lui route le flux (filtres FIR, convolution, correction de pièce) et l'EQ/loudness interne est court-circuité ; sinon, repli transparent sur le DSP interne.

## Catalogue de thèmes communautaire (#155)

**Où** : **Réglages → Catalogue de thèmes** (URL du registre configurable, persistée dans `config.toml` sous `[settings.themes]`).

Le registre est un `index.json` servi en HTTPS (par défaut :
`https://raw.githubusercontent.com/mjcc30/auris-themes/main/index.json`) :

```json
{
  "version": 1,
  "updated_at": "2026-12-08T00:00:00Z",
  "themes": [
    {
      "id": "classipod-dark", "name": "Classipod Dark", "version": "1.2.0",
      "authors": ["Jean Dupont"], "license": "MIT", "description": "…",
      "preview_url": "https://…/classipod-dark.png",
      "asset_url": "https://…/classipod-dark.zip", "sha256": "…64 hex…"
    }
  ]
}
```

Un `asset_url` en `.zip` ne doit contenir que `{id}.css` (requis),
`{id}.json` (schéma de réglages optionnel) et `{id}.png` (aperçu optionnel) —
tout autre nom de fichier ou chemin dangereux est rejeté. Toute autre URL
d'asset est un fichier CSS brut écrit dans `<data-dir>/themes/{id}.css`.

API :

- `GET /api/themes/catalog?refresh=true` — registre proxifié avec cache disque
  local (`<data-dir>/theme-catalog.json`, 1 h).
- `POST /api/themes/{id}/install-from-catalog` — télécharge l'asset
  (HTTPS uniquement, plafond 8 Mo), vérifie le sha256, installe le pack dans
  `<data-dir>/themes/`, puis l'**active** (`appearance.theme = id`, persisté
  dans `config.toml`) en un clic. 404 id inconnu, 409 déjà installé.
- `GET /api/packs/theme-asset/{id}.png` / `{id}.json` — aperçu local et schéma
  de réglages d'un pack installé.

Un pack peut déclarer des réglages spécifiques par thème (`{id}.json`, ex.
couleur d'accent Classipod) : les valeurs sont stockées dans
`appearance.theme_settings` (`config.toml`) et exposées au CSS en variables
`--ts-<clé>` ; la clé `accent` remplace l'accent global tant que le thème est
actif.

## Modules core (#155)

**Où** : **Réglages → Modules** — interrupteurs des fonctionnalités intégrées
(Flow, Automix, Sing, Cover Flow, badge IA, Rich Presence, hors-ligne),
persistés dans `config.toml` (`[settings.modules]`) et appliqués à chaud.

API : `PUT /api/settings/modules` avec la map complète des modules
(`{"flow": true, "automix": true, …}`) — validée, persistée, appliquée
immédiatement ; `GET /api/settings` renvoie les toggles courants.

## Plugins communautaires (UI) (#155)

**Où** : la vue **Plugins** dans la barre latérale.

**Test pas à pas** :
1. Ouvrez **Plugins** — le catalogue des plugins communautaires se charge (URL du registre configurable dans les réglages).
2. Installez ou activez un plugin, puis ouvrez **Réglages** pour vérifier que ses réglages apparaissent.

**À observer** : les plugins installés sont actifs immédiatement et leurs réglages sont persistés dans `config.toml`. Capture : [screenshot-plugins.png](../assets/screenshot-plugins.png).
