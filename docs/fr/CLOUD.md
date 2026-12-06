# Compte Auris & services cloud hébergés (étude — #157)

Étude inspirée du modèle premium d'Obsidian (https://obsidian.md/pricing) :
**le core reste gratuit et open source (AGPL v3), les services hébergés sont
payants.** Rien n'est implémenté ici — ce document sert de base à une
discussion GitHub avant toute implémentation.

## 1. Spec produit & modèle de licence

| Composant | Licence / modèle | Prix |
|---|---|---|
| Cœur Auris (le binaire, ce dépôt) | AGPL-3.0 | gratuit |
| Plugins & thèmes communautaires (catalogues #154/#155) | AGPL-compatible, publiés sous compte Auris gratuit | gratuit |
| Backup ZIP local + WebDAV (#40) | AGPL, auto-hébergé | gratuit |
| **Auris Sync** (coffre hébergé, chiffré de bout en bout) | service hébergé | abonnement |
| **Auris Publish** (site public depuis sa bibliothèque) | service hébergé | abonnement (scope optionnel) |
| **Catalyst** (builds bêta anticipés + votes roadmap) | tier insider | paiement unique ou inclus dans Sync |
| **Licence commerciale** (embarquer Auris sans AGPL, pour les intégrateurs) | licence propriétaire du core | par poste / par appareil |

Ce qui reste AGPL : tout ce qui est dans ce dépôt, pour toujours. Ce qui est
payant : uniquement les **services hébergés** (Sync, Publish) et la **licence
commerciale**. Note : l'AGPL n'atteint pas les utilisateurs SaaS, mais le
cœur reste AGPL de toute façon — la licence commerciale est la seule
exception, vendue aux intégrateurs (boutiques, installateurs domotique) qui
embarquent Auris dans un produit.

## 2. Auris Sync — architecture (E2E, zero-knowledge)

Sync est la version hébergée du backup ZIP + WebDAV existant (#40), avec
historique de versions.

- **Les clés restent sur le client.** Chaque appareil génère une paire de
  clés X25519 (chiffrement) + Ed25519 (signature), éventuellement scellée
  par une passphrase (KDF Argon2id). Les clés ne quittent jamais l'appareil ;
  le serveur est **zero-knowledge**.
- **Contenu du coffre.** `config.toml`, playlists, favoris, pins, réglages,
  réglages de thème → chiffrés avec [age](https://age-encryption.org) vers la
  clé publique de l'appareil, adressés par contenu (sha256). Un **manifest**
  signé (Ed25519) liste les blobs + horodatage + id appareil.
- **Multi-appareils.** Partager un coffre = rechiffrer le manifest pour la
  clé publique de l'appareil destinataire (age accepte plusieurs
  destinataires). Révocation d'un appareil = rechiffrement sans ce
  destinataire + entrée de révocation publiée.
- **Historique.** Chaque synchro dépose un nouveau snapshot ; le serveur
  conserve les N derniers manifests (politique de rétention). Conflits :
  last-writer-wins par fichier (id appareil + horodatage dans le manifest
  signé) ; des branches par appareil sont possibles en v2.
- **API (le serveur ne voit que des octets opaques) :**
  `PUT /v1/vaults/{id}/blobs/{sha256}`, `GET /v1/vaults/{id}/manifest`,
  `GET /v1/vaults/{id}/history`, `POST /v1/vaults/{id}/sync` (delta).

## 3. Auris Publish (scoping)

Publier un site public depuis sa bibliothèque (équivalent Obsidian Publish).
Scope v1 : **galerie en lecture seule** (pochettes, métadonnées, playlists)
site statique ; **pas d'hébergement audio** en v1 (coût de bande passante) —
l'audio reste sur le stockage/source de l'utilisateur. Compte Auris requis ;
file de modération comme les catalogues.

## 4. Comptes auteurs pour les catalogues (#154 / #155)

Publier un plugin ou un thème dans les registres communautaires
(`mjcc30/auris-plugins`, `mjcc30/auris-themes`) requiert un **compte Auris
gratuit** : file de modération, index signé (clé Ed25519 du registre), liste
de révocation. Le format de l'`index.json` est déjà documenté dans
PLUGIN_SYSTEM.md et GUIDES.md.

## 5. Catalyst

Accès anticipé aux builds bêta (l'updater a déjà un canal `beta`) + votes
pondérés sur la roadmap (Discussions GitHub) + badge insider dans l'UI.
Prix : contribution unique ou inclus dans Sync.

## 6. Maquettes UI (wireframes texte) — Réglages → « Compte Auris »

```
┌─ Compte Auris ────────────────────────────────┐
│  jean@example.org          [plan : Free ▾]    │
│  Plan : Sync 5 Go · 100 versions · 1 an       │
│  [Gérer l'abonnement]  [2FA]  [Se déconnecter]│
│                                               │
│  Appareils liés (2)                           │
│  ├ RPi4 salon      dernière synchro 12:03  [×]│
│  └ PC bureau       dernière synchro hier   [×]│
│                                               │
│  Licence commerciale                          │
│  [Clé de licence ____________]  [Activer]     │
└───────────────────────────────────────────────┘
```

## 7. Estimation des coûts d'hébergement (Sync)

Hypothèses : coffre moyen 5 Mo (config + playlists + favoris + pochettes),
10 000 utilisateurs, 30 versions conservées, une synchro/jour, deltas.

- Stockage : 10 000 × 5 Mo × 30 ≈ **1,5 To** → Backblaze B2 (~6 $/To/mois)
  ≈ **9 $/mois** ; à 100 000 utilisateurs ≈ 90 $/mois.
- Bande passante : synchros delta uniquement, négligeable (< 1 To/mois à
  10k utilisateurs).
- Calcul/CDN : un petit VPS + stockage objet, < 20 $/mois.
- **Total ≈ 30 $/mois à 10k utilisateurs.** À 4,99 €/mois l'abonnement
  Sync, seuil de rentabilité ≈ 6 abonnés ; viser quelques % de conversion.

Tiers proposés : **Gratuit** (100 Mo, 5 versions, sans historique) ·
**Sync** 4,99 €/mois (5 Go, 100 versions, historique 1 an) · **Publish**
+2 €/mois · **Catalyst** 25 € une fois (ou inclus dans Sync).

## 8. Questions ouvertes pour la discussion

1. Prix et tiers — 4,99 €/mois est-il le bon prix, le tier gratuit assez généreux ?
2. Hébergement : uniquement UE (RGPD), quel hébergeur (Hetzner + B2 ? OVH ?) ?
3. Publish héberge-t-il un jour de l'audio, ou délègue-t-il toujours au stockage de l'utilisateur ?
4. Licence commerciale : enforcement par clé signée hors-ligne ou système d'honneur ?
5. Identifiant de compte : e-mail + lien magique, ou OAuth (GitHub/Google) ?
