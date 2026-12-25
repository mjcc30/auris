# Auris v0.9.0 — Beta sûre (2026-12-19)

La v0.9.0 est la **release beta** : elle embarque les correctifs de sécurité,
d'intégrité des données et d'audio temps réel de l'audit du 2026-12-15, plus
tout ce qui a été fusionné depuis la v0.8.0 (654 pull requests). La milestone
GitHub « v0.9.0 - Beta sûre » s'est fermée avec 113 issues. Ces notes sont
choisies à la main ; la liste complète est liée à la fin.

## Sécurité

- Les requêtes venant d'une autre origine sont refusées et le CORS permissif
  est supprimé (#588, #589, PR #660).
- Tous les secrets sont masqués dans `GET` et `PUT /api/settings` (#590,
  PR #705), et ceux des sources sont masqués et conservés à l'édition d'une
  source (#739, PR #744).
- MPD exige le token d'accès et borne la longueur des lignes (#602, PR #699).
- librespot et whipper sont lancés sans `cmd /C`, ce qui supprime une injection
  de commande sous Windows (#591, PR #652).
- La publication du nightly attend une approbation humaine (#593, PR #641) ;
  le workflow `pr-screenshots` n'exécute plus le code d'une PR avec un token
  (#594, PR #645) ; les actions tierces sont épinglées par SHA (#595,
  PR #642, #646).
- La restauration de sauvegarde valide puis écrit `config.toml` de façon
  atomique (#702, PR #711).

## Données et intégrité

- `config.toml` est écrit de façon atomique (#596, #597, PR #690) ; un fichier
  illisible n'est jamais écrasé (#598, PR #698) ; le cycle charger-modifier-
  sauvegarder passe par un seul verrou partagé (#599, PR #704).
- Les JSON des radios, podcasts, multiroom et téléchargements ne sont plus
  écrasés après une corruption (#600).
- Le réveil ne sonne que dans sa minute prévue (#601, PR #678).
- La recherche de la bibliothèque ignore la casse et les accents (PR #695).
- Le scan de la bibliothèque est parallèle, avec une progression en direct
  (#319, PR #335).
- Un fichier cache partiel est purgé après une erreur disque (#722) ; la
  lecture distante repasse en streaming direct quand le cache disque échoue
  (#643, PR #720).

## Audio et lecture

- **Sortie DSD native sous Linux (ALSA) jusqu'au DSD512** (PR #789), avec un
  réglage et un Signal path exact (#794, PR #799) ; un flux DSD affiche son
  vrai débit (#754, PR #758) et est converti en PCM pour la sortie navigateur
  (#753, PR #760).
- **Champ codec** dans le format audio et badge FLAC (#727, PR #797).
- Chemin audio temps réel : plus de `unwrap` dans le callback (`try_read`,
  PR #716), chaîne EQ construite hors du thread audio (#605, PR #717), tampons
  alloués une seule fois (#606, PR #718), verrous empoisonnés tolérés dans le
  player (#613, PR #719), karaoké + EQ en une seule fonction (#618, PR #694).
- Un underrun ne compte plus comme de la lecture (#607, PR #700).
- Repasser de « Jouer ici » au DAC local le rouvre (#656, PR #658).
- Shuffle, repeat et seek fiabilisés, cache du service worker versionné
  (#562, PR #721).
- Cache disque et pré-roll des flux distants comme archive.org (#578,
  PR #583) ; démarrage plus rapide des pistes archive.org (PR #687).
- Le worker SMB n'affame plus son runtime, ce qui figeait la lecture NAS
  (#655, PR #657).

## Sources

- **Qobuz** : lecture en mode token corrigée (PR #696), `request_sig` (#580),
  titre, artiste et album conservés (#714, PR #726), connexion par token
  (#289, PR #341), parité play.qobuz.com (#510, PR #511) et rails éditoriaux
  sur l'accueil (#83, PR #518) ; un test d'intégration avec mock et un badge de
  format honnête arrivent avec la PR #780. La connexion par identifiant et mot
  de passe n'a pas pu être confirmée sans vrai compte : l'erreur renvoie vers
  la connexion par token.
- **Internet Archive** : filtres de format et DSD, accès direct par URL (#150,
  PR #292), tags complets des pistes (#664, PR #764), chips de format dans
  Parcourir (#552), actions d'item dans Parcourir (PR #805).
- **Liens Spotify** (#582) : lecture d'un lien via la page embed (PR #749),
  recherche des pistes sur les autres sources (PR #759) et sur archive.org
  (PR #766), lecture d'un lien depuis les autres sources (PR #777), liens
  Spotify dans la Recherche (PR #804).
- Tidal : connexion OAuth PKCE (#290, PR #291) et parité tidal.com (#514,
  PR #515).
- Sortie Chromecast (CastV2) (#28, PR #532) et sortie Bluetooth (#34, PR #527).
- Albums dans des archives `.zip`, lus à la volée ou extraits (#152, PR #295).

## Mises à jour signées (minisign)

- Les archives nightly sont signées avec minisign et le module de mise à jour
  vérifie la signature avec une clé compilée dans le binaire avant d'écrire quoi
  que ce soit (#530, PR #735, #751).
- Le comparateur de versions nightly tient compte de la base (#530, PR #778).
- Mise à jour en un clic depuis Réglages (#309, PR #310) ; installation
  utilisateur sans root, multiplateforme (PR #424) ; mise à jour Windows
  corrigée (#738).

## Interface

- Parcourir : racine « Toutes les sources » (#160), rail « Épinglés » (#174),
  bouton Retour qui revient à la recherche (#671, PR #763), arborescence réelle
  de la source dans le fil d'Ariane (#317, PR #333).
- Recherche v2 avec chips, filtres et tri (#477, PR #488) ; résultats classés
  par source avec une icône de source par résultat (#767, PR #776).
- Tokens de forme, modales, états vides et file façon Nova (PR #433 à #438,
  #432) ; rebrand Or & Noir (#417).
- Accessibilité : contraste WCAG 2.1 AA sur tous les thèmes et audit axe-core
  (#216, PR #350), taille de texte réglable (#178, PR #304), réglages
  « Avancé » par carte (#215, PR #343), raccourcis clavier (#176).
- Budget du premier écran sous 250 Ko gzip avec des vues chargées à la demande
  (#177, PR #303).
- Réglages découpés par domaine (#644, PR #752).

## Plateformes et CI

- Cibles de release : Linux x86_64/aarch64/armv7, macOS aarch64 et Windows
  x86_64, plus les `.deb`, `.rpm`, l'installeur Windows et un bundle Flatpak.
- Build Docker multi-arch en parallèle (#490, PR #491) ; les jobs de release ne
  tournent que sur les tags de version (#163).
- Tests de mutation renforcés sur les runners auto-hébergés (PR #709, #710,
  #782, #800).
- `power_control = true` par défaut (#534).
- Aperçu de chaque PR sur Pages en mode démo (#480, PR #489).

## Outillage

- Une seule commande pour toutes les vérifications : `python tools/check.py`
  (PR #686).
- Projections : registre des sources et jobs de la CI (PR #659), règles de
  dépendances entre crates appliquées (PR #683).
- Score UX/UI/DX avec ratchet et couverture front (#479, PR #483).
- Suite de benchmark des agents, code et revue (PR #807).
- `verify_sha256` et `to_hex` centralisés dans `auris-core` (PR #806).

## Changements incompatibles / à savoir

- **Canal nightly** : une mise à jour est refusée si la signature minisign de
  l'archive ne correspond pas à la clé embarquée dans le binaire ; il n'y a pas
  de repli sur le sha256 (PR #735, #751). Un build ancien sans cette clé ne peut
  pas passer à un nightly signé.
- **Qobuz** : la connexion par token est celle qui est prise en charge (#580) ;
  la connexion par identifiant et mot de passe n'est pas confirmée.
- **API web** : une requête dont l'`Origin` diffère du `Host` est désormais
  refusée (#589) ; `GET /api/settings` ne renvoie plus les secrets (#590).
- **MPD** : quand un token d'accès est défini, les clients MPD doivent
  l'envoyer (#602).
- La v0.9.0 est la beta, les versions `v0.9.x` la corrigent ; la v1.0.0 suit la
  vérification finale.

Liste complète : [v0.8.0...v0.9.0](https://github.com/mjcc30/auris/compare/v0.8.0...v0.9.0).
