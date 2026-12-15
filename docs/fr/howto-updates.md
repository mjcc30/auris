# Mises à jour d'Auris — mode d'emploi

## Canaux de release (#201, #285)

| Canal | Définition | Où |
|---|---|---|
| `nightly` (défaut) | Prerelease roulante rebuildée chaque nuit depuis `main` | Release GitHub taguée `nightly` |
| `stable` | Releases semver `v*` | Releases GitHub (publiées à partir de la v1.0.0 — #285) |

Jusqu'à la v1.0.0, seul `nightly` est publié. Le tag `nightly` est **remplacé**
à chaque build ; l'UI compare les 8 premiers caractères du sha du commit pour
détecter un nouveau build (ex. `nightly-7fef8411`).

Chaque build n'est publié qu'après l'approbation du run par un mainteneur : le
job de publication tourne dans l'environment GitHub `release`, qui exige un
relecteur (#593). Un merge sur `main` n'arrive donc jamais seul chez les
utilisateurs.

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

## Mises à jour automatiques

`auto_update = true` (défaut) dans `<data-dir>/config.toml` : au démarrage,
Auris interroge GitHub et peut appliquer la mise à jour sans interaction.
Désactivez avec `--no-auto-update` ou `AURIS_AUTO_UPDATE=false`.

## Changer de canal dans config.toml

```toml
update_channel = "nightly"   # ou "stable" — l'UI persiste le select ici (#309)
```
