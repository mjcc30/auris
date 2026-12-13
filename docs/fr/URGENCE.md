# Procédure d'urgence — #163

Que faire si GitHub (dépôt ou Actions) disparaît, si les minutes CI fondent,
ou si GitLab tombe aussi. Le miroir est **gitlab.com/maxime.cordeiro1/auris**
(synchronisé depuis GitHub par `.github/workflows/mirror.yml` quand le secret
`GITLAB_MIRROR_TOKEN` existe, et par le pipeline planifié GitLab
`sync-from-github`, voir `.gitlab-ci.yml`).

## Checklist de mise en place du miroir (côté proprio, une fois)

1. PAT GitLab avec `write_repository` sur gitlab.com/maxime.cordeiro1, stocké
   comme **secret de dépôt GitHub `GITLAB_MIRROR_TOKEN`** (jamais dans git).
   Le contexte `secrets` est interdit dans les `if:` de workflows, donc
   `mirror.yml` lit le jeton via `env:` et saute le push au runtime tant qu'il
   est absent — les runs restent verts dans les deux cas.
2. Sur le projet miroir GitLab : **Settings > Repository > Protected branches
   > `main`** — la déprotéger, ou activer « Allowed to force push »
   (`allow_force_push` vaut actuellement `false` et refuse le
   `git push --force` du miroir avec une 403). Le miroir réécrit l'historique :
   le force est requis.
3. Schedule GitLab (pipeline_schedules) : plus besoin de variable — un pipeline
   planifié ne fait QUE la synchro par défaut depuis !519 (`SYNC=0` désactive).
   Un runner self-hosted tagué sur le projet supprime la dépendance au quota de
   runners partagés (400 min/mo en gratuit) — voir RUNNERS.md.
4. Vérifier : push sur `main` -> run `mirror.yml` vert côté GitHub et
   `gitlab.com/maxime.cordeiro1/auris` main == main GitHub en quelques minutes.

## 0. Exercice trimestriel — perte simulée (dernier run : 2026-12-06)

```bash
git clone https://gitlab.com/maxime.cordeiro1/auris.git /tmp/mirror-test
cd /tmp/mirror-test && git fsck          # intégrité
git log --oneline -1                     # comparer le sha avec main de github.com/mjcc30/auris
```

Résultat 2026-12-06 : clone + `git fsck` OK, miroir à `8d6d5d7` (en retard — le
schedule GitLab avait perdu sa variable `SYNC=1` et le quota de runners
partagés était épuisé ; corrigé par le push GitHub `mirror.yml`). Depuis
(.gitlab-ci.yml) : un pipeline planifié ne fait QUE la synchro par défaut
(`SYNC=0` pour désactiver), donc un schedule qui perd ses variables ne peut
plus brûler le quota avec la CI complète ni laisser le miroir en retard.
Rejouer cet exercice après chaque changement de la synchro.

## 1. Dépôt GitHub supprimé ou compte bloqué

1. Cloner le miroir : `git clone https://gitlab.com/maxime.cordeiro1/auris.git`
   (si GitLab est aussi down, prendre le dernier clone local / la copie du RPi4).
2. Recréer le dépôt sur GitHub (même nom `mjcc30/auris` si possible, pour
   conserver les URLs), puis `git push --all --force` + `git push --tags --force`.
3. Restaurer les secrets (`GITLAB_MIRROR_TOKEN`, jetons de release, clé de
   déploiement Pages) depuis le gestionnaire de mots de passe — **jamais depuis
   l'historique git**.
4. Réactiver : Actions, Pages (workflow `pages.yml`), protection de branche sur
   `main`, webhooks, Discussions.
5. Annoncer dans les Discussions + mettre à jour HANDOFF.md.

## 2. GitHub Actions indisponible ou minutes épuisées

- Les PR continuent d'avoir de la CI sur le **miroir GitLab** : `.gitlab-ci.yml`
  tourne sur les merge requests (fmt, clippy, rust-tests, ui, docs).
- Pour les jobs lourds, les router vers un runner auto-hébergé — voir RUNNERS.md.
- Le dépôt lui-même n'est pas affecté : les releases ne sont buildées par
  `release.yml` que quand Actions revient ; le RPi4 garde sa build installée et
  son service systemd (auto_update=false par défaut sur le rig).

## 3. GitLab down aussi

- La source de vérité reste tout clone local + le dépôt GitHub lui-même.
- Le RPi4 (192.0.2.59) et les machines de dev continuent hors-ligne ; les
  builds sont reproductibles depuis les sources (BUILD.md) — aucune dépendance
  aux deux forges.

## 4. Hygiène des secrets pendant un incident

- Si un jeton a pu fuiter (dépôt rendu public, runner compromis) : révoquer
  D'ABORD sur la forge, puis renouveler, puis auditer. Ne jamais commit de
  jeton dans git, même chiffré — l'historique est éternel. Voir le skill
  security-baseline.
- `GITLAB_MIRROR_TOKEN` ne vit que dans les secrets GitHub et dans la config du
  runner GitLab ; `mirror.yml` se saute lui-même tant que le secret est absent.
