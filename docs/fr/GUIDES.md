# Guides des fonctionnalités — testez pas à pas

Chaque guide indique **où se trouve la fonctionnalité**, **comment la tester pas à pas** et **ce que vous devez observer**. Les captures sont générées par `ui/scripts/screenshots.mjs` (après `npm run build` dans `ui/`, lancer `node ui/scripts/screenshots.mjs` depuis la racine du dépôt) et stockées dans `docs/assets/`.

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
