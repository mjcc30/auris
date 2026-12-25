# Auris — l'oreille avant tout

**Lecteur audiophile cross-plateforme en un seul binaire Rust.**

*Self-hosted music server & bit-perfect music player — alternative open source à
Volumio, moOde, Navidrome, Roon (NAS SMB/DLNA, DAC USB DSD256, API Subsonic + MPD,
PWA, Docker).*

Branchez un Raspberry Pi + un DAC USB, pointez-le vers votre NAS,
ouvrez `http://<ip>:3000` depuis votre téléphone : votre musique joue
**bit-perfect** — le fichier arrive au DAC exactement tel qu'enregistré, sans
altération — jusqu'au **DSD256**.

![palette](../assets/logo.png)

![Interface web Auris — accueil](../assets/screenshot-home.png)

> Envie de quitter Volumio, moOde, Navidrome ou Roon ? Voir le
> [comparatif « alternatives à Volumio »](alternatives.md).

## Démarrage rapide — 3 étapes

1. **Ajoutez une source** : Réglages → Sources → votre NAS (SMB), un dossier
   local ou un service de streaming.
2. **Scannez** : bouton « Scanner la source » — la bibliothèque se remplit en
   arrière-plan.
3. **Écoutez** : ouvrez Parcourir, choisissez un morceau, appuyez sur lecture —
   depuis n'importe quel écran du réseau.

## Pourquoi Auris ?

- **Un seul binaire**, clé en main : Raspberry Pi, Linux, macOS, Windows.
- **Votre NAS** (SMB/CIFS, UPnP/DLNA) ou vos fichiers locaux, sans cloud.
- **Bit-perfect** : aucun ré-échantillonnage, DSD64–256 via DoP jusqu'au DAC.
- **Interface web style Spotify**, embarquée dans le binaire, pilotable depuis
  n'importe quel écran du réseau.
- **Avis de mise à jour** depuis les releases GitHub : Auris n'installe jamais une mise à jour tout seul.
- **AGPL v3** : le code reste libre, les plugins communautaires inclus.

## Installation en une ligne

```bash
curl -fsSL https://raw.githubusercontent.com/mjcc30/auris/main/install.sh | sudo bash
```

Puis ouvrez **http://<ip-de-la-machine>:3000**.

## Liens

- [Code source](https://github.com/mjcc30/auris) · [Releases](https://github.com/mjcc30/auris/releases)
- [Kanban](https://github.com/users/mjcc30/projects/2) · [Roadmap](ROADMAP.md)
- [Guides des fonctionnalités](GUIDES.md) · [Mises à jour & canaux](howto-updates.md) · [Référence CLI](cli.md) · [Bêta testeurs](BETA.md) · [Signaler un bug](BUG_REPORTING.md)
- [Manifeste](https://github.com/mjcc30/auris/blob/main/MANIFESTO.md) · [Contribuer](https://github.com/mjcc30/auris/blob/main/CONTRIBUTING.md)
