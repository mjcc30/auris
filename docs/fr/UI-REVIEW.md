# Revue visuelle des PR UI (100 % self-hosted)

Comment comparer **v1 (main) vs v2 (branche de PR) en un clic**, avec un verdict
chiffré — sans aucun service payant (pas de Chromatic/Argos/Percy) : runners
GitHub Actions + stockage git (branche `pr-screenshots`) + artefacts CI.

## Le pipeline (#322 + #478)

`Actions → PR screenshots → Run workflow` (entrée `pr_number`) exécute
`.github/workflows/pr-screenshots.yml` :

1. **Captures après** : build de la tête de la PR + `node e2e/screenshots.mjs`
   (vues standard : `home`, `browse`, `browse-source`, `sources`, `queue`,
   `radios`, `settings`, + `issue-<N>` si un scénario existe) → `/tmp/shots-after`.
2. **Captures avant** : build de `main` dans un *worktree* (le checkout principal
   reste sur la PR) → `/tmp/shots-before`.
3. **Diff chiffré** (#478) : `node e2e/visual-diff.mjs --before … --after …`
   compare chaque vue avec **pixelmatch** et produit :
   - `pr-<n>/diff/<vue>.png` : image "après" avec les pixels modifiés surlignés ;
   - `pr-<n>/visual-diff.json` : `{threshold_pct, views:[{view, pct, ok, status}]}` ;
   - un artefact CI `pr-<n>-visual-diff` (PNG + JSON, 30 jours).
4. **Commentaire PR idempotent** : tableau `vue → % de pixels modifiés → seuil →
   statut (OK/régression) → lien diff`, posté ou mis à jour via
   `tools/pr-comment.mjs` (marqueur `<!-- auris-visual-diff -->` : un seul
   commentaire, jamais de spam).

Tout est poussé sur la branche `pr-screenshots` : `pr-<n>/{before,after,diff}/`
et `pr-<n>/visual-diff.json`, adressables en raw :
`https://raw.githubusercontent.com/mjcc30/auris/pr-screenshots/pr-<n>/after/home.png`
(le raw peut avoir ~20 s de latence après un push).

## Lire le verdict

- **Seuil** : 0,5 % de pixels modifiés par vue (1600×900). Une vue au-delà =
  `régression` ; la PR doit justifier le changement (design validé) ou le
  corriger.
- **Cas limites** : vue ajoutée/supprimée → 100 % (status `added`/`removed`) ;
  tailles d'image différentes → l'aire en plus compte comme modifiée.
- **Bruit** : les captures avant/après tournent dans le même job, mais le
  timing d'animation peut faire varier quelques pixels : le scoring tolère une
  vue au-delà du seuil (marge 15 points, voir `UXDX-SCORE.md`).

## Alimentation du scoring UX/UI/DX (#479)

Le job `uxdx-score` de la CI récupère `pr-screenshots/pr-<n>/visual-diff.json`
(si publié) et l'injecte comme entrée `visual-diff` (catégorie **UI**) du
score. Sans publication, l'entrée est `missing` et **ignorée par le ratchet**.

## Rejouer en local

```bash
cd ui && npm ci && npm run build
node e2e/screenshots.mjs --out /tmp/after --port 4173        # build courant
# build de main dans un worktree, puis :
node e2e/screenshots.mjs --out /tmp/before --port 4174
node e2e/visual-diff.mjs --before /tmp/before --after /tmp/after \
  --out /tmp/diff --json /tmp/visual-diff.json --threshold 0.5 [--strict]
npm run test:scripts    # tests node:test de e2e/visual-diff.mjs (ui/tests/)
```

`--strict` fait sortir le script en 1 si une vue dépasse le seuil (utile en
local pour bloquer avant de pousser).
