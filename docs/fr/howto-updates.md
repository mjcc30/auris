# Mises à jour d'Auris — mode d'emploi

## Canaux de release (#201, #285)

| Canal | Définition | Où |
|---|---|---|
| `nightly` | Prerelease roulante rebuildée chaque nuit depuis `main` | Release GitHub taguée `nightly` |
| `stable` | Releases semver `v*` | Releases GitHub (publiées à partir de la v0.9.1, #285) |

Une installation suit le canal écrit dans son `config.toml`. Sans canal écrit, un
build stable (fait depuis un tag `v*`) suit `stable`, et tout autre build (nightly,
ou compilé par vous) suit `nightly` (#971).

Le canal `stable` commence avec la v0.9.1. Le tag `nightly` est **remplacé**
à chaque build. Une nightly est proposée quand son commit diffère de celui du build
installé (ex. `nightly-7fef8411`), mais jamais quand ce commit est plus ancien (#971).

Chaque build n'est publié qu'après l'approbation du run par un mainteneur : le
job de publication tourne dans l'environment GitHub `release`, qui exige un
relecteur (#593). Un merge sur `main` n'arrive donc jamais seul chez les
utilisateurs.

## Premier démarrage après le changement de base (#1166)

Jusqu'à 0.9.1, Auris garde sa bibliothèque dans le dossier `library/`. Le premier
démarrage d'une version plus récente la copie dans une nouvelle base,
`library.sqlite`, avant que l'interface réponde. Rien n'est demandé.

- Il faut en espace libre trois fois la taille de `library/`, plus 64 Mo. Avec moins,
  Auris continue avec l'ancienne base, le dit dans le journal et réessaie au démarrage
  suivant.
- L'ancien dossier n'est pas modifié, et il est conservé pendant deux versions.
- Retour à une version plus ancienne : elle ouvre l'ancien dossier, donc la
  bibliothèque est comme avant la mise à jour. Elle ne voit pas ce qui a changé
  depuis, comme les nouveaux favoris. Une fois remis à jour, Auris montre sa propre
  bibliothèque, sans ce que l'ancienne version a changé, et le dit dans le journal.
- Pour passer vos favoris, playlists, notes et historique de l'une à l'autre, utilisez
  **Réglages → Sauvegarde**, qui marche dans les deux sens.

## Depuis l'interface web

1. Ouvrez **Réglages → Système**. La ligne **Mise à jour** affiche la version
   installée, le canal (select `stable` / `nightly`) et la dernière vérification.

   ![Réglages → Système](../assets/screenshot-settings-system.png)

2. Cliquez sur **« Vérifier les mises à jour »**. Si une version est disponible,
   un badge vert apparaît sur la ligne **Système** :

   ![Badge mise à jour disponible](../assets/screenshot-update-badge.png)

3. Cliquez sur la ligne : la modale de mise à jour s'ouvre avec les notes de
   version et le bouton **« Mettre à jour »**.

   ![Modale de mise à jour](../assets/screenshot-update-modal.png)

4. Confirmez : une barre de progression avance avec **« N'éteignez pas
   l'appareil »**. Le backend télécharge le binaire, le remplace et redémarre.

5. Pendant le redémarrage du serveur, l'UI affiche l'overlay
   **« Connexion perdue »** et **se reconnecte automatiquement** dès que le
   backend répond à nouveau (#380) — pas besoin de rafraîchir la page. Si
   l'appareil redémarre ou se met à jour, cela peut prendre quelques minutes.

   ![Overlay connexion perdue](../assets/screenshot-conn-lost.png)

## En ligne de commande

```bash
auris update     # vérifie + applique une mise à jour depuis les releases GitHub
auris version    # ex. auris 0.9.0 (nightly-164-g9910b0d, build 2026-12-09 14:18 UTC)
```

La référence CLI complète (avec sorties réellement capturées) est sur la page
[Référence CLI](cli.md).

## Vérification des mises à jour

Auris n'installe jamais une mise à jour tout seul. Avec `auto_update = true` (défaut)
dans `<data-dir>/config.toml`, le serveur interroge GitHub toutes les 6 heures et écrit
seulement une ligne dans son journal quand une mise à jour existe. Vous l'installez
depuis l'interface web ou avec `auris update`. Désactivez cette vérification avec
`--no-auto-update` ou `AURIS_AUTO_UPDATE=false` ; l'interface web vérifie quand même à
son ouverture.

## Revenir à une version plus ancienne

Auris ne le fait pas tout seul. Faites d'abord une sauvegarde dans
**Réglages → Sauvegarde**. Ensuite, avec la 0.9.2 en exemple (les paquets sont sur sa
[page de release](https://github.com/mjcc30/auris/releases/tag/v0.9.2)) :

- **Debian** : `sudo apt install --allow-downgrades ./auris_0.9.2-1_amd64.deb` (le
  paquet `arm64` sur un Pi 64 bits).
- **Fedora** : `sudo dnf downgrade ./auris-0.9.2-1.x86_64.rpm`.
- **Docker** : le tag `ghcr.io/mjcc30/auris:0.9.2` au lieu de `latest`.
- **Archive, Windows portable** : arrêtez Auris et remplacez le programme.

Sur Debian 12 et Raspberry Pi OS 12, ne revenez pas en arrière sur ARM : les programmes
ARM des versions 0.9.1 et 0.9.2 n'y démarrent pas (#1223).

Avec `auto_update`, Auris dit seulement qu'une version plus récente existe ; il ne
l'installe pas.

Entre la 0.9.2 et la 0.9.3, aucune donnée n'est perdue. Pour revenir à la 0.9.1 ou plus
ancien, lisez d'abord
[le changement de base](#premier-demarrage-apres-le-changement-de-base-1166).

## Changer de canal dans config.toml

```toml
update_channel = "nightly"   # ou "stable" — l'UI persiste le select ici (#309)
```
