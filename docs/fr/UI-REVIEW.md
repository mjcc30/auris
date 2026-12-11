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

## Preview de PR en un clic (#480)

À chaque PR touchant `ui/**`, `.github/workflows/pr-preview.yml` build l'UI en
**mode démo** (`VITE_DEMO=1 VITE_BASE=/auris/pr/<n>/ npm run build`) et la
déploie sur GitHub Pages sous `/pr/<n>/` :

- **URL de la PR** : `https://mjcc30.github.io/auris/pr/<n>/` — postée
  automatiquement en commentaire de PR (marqueur `<!-- auris-pr-preview -->`,
  idempotent via `tools/pr-comment.mjs`).
- **URL de main** : `https://mjcc30.github.io/auris/pr/main/` — ouvrez les deux
  côte à côte pour comparer **v1 vs v2 en un clic**.
- **Index** : `https://mjcc30.github.io/auris/pr/` liste les previews actives.

**Mode démo** (Pages ne sert que du statique, pas de backend) : les réponses
`/api/*` sont rejouées depuis `__demo__/manifest.json` (167 routes enregistrées
à la build par `ui/e2e/record-mock.mjs` à partir du mock e2e), les pochettes
servent un PNG placeholder (`__demo__/cover.png`), le WebSocket est désactivé
et les mutations répondent `200 {}` : la preview sert à **revoir l'UI**, pas à
écouter de la musique. SPA statique : en cas de rechargement, repartir de la
racine de la preview (`/pr/<n>/`).

**Nettoyage** : à la fermeture de la PR, `/pr/<n>/` disparaît au prochain
déploiement du site (réassemblé depuis les seules PR ouvertes par
`tools/pages-assemble.mjs`) et l'artefact CI `pr-preview-<n>` est supprimé
(best-effort). Coût : nul (Pages gratuit, artefacts 30 jours).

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

## Checklist de revue humaine — heuristiques Nielsen + SUS (#482)

Chaque PR UI embarque cette checklist (remplie pour les vues modifiées) avec
les captures avant/après. Elle complète les gates automatisés (visual diff,
a11y, e2e) — elle **n'est pas** exécutée en CI.

### Les 10 heuristiques de Nielsen (remplies pour la Recherche v2, #477)

| # | Heuristique | Verdict Recherche v2 |
| --- | --- | --- |
| 1 | Visibilité du statut système | « Recherche… » pendant le chargement, compteur « N résultats pour « q » », état vide avec suggestion |
| 2 | Parler le langage de l'utilisateur | Chips de catégories avec compteurs (comme les sites de torrents) ; libellés de tri explicites (« Titre A→Z », « Durée décroissante ») |
| 3 | Contrôle et liberté | Entrée ou bouton lance la recherche ; les chips basculent catégorie/source ; le dé = requête aléatoire |
| 4 | Cohérence et standards | Mêmes composants chip/select/carte que le reste de l'app ; titre dans la topbar comme toutes les vues (pas de h1 en double) |
| 5 | Prévention des erreurs | Requête vide = rien ; une catégorie à 0 résultat retombe sur « Tous » ; filtre de format masqué s'il n'y a qu'un format |
| 6 | Reconnaissance plutôt que mémoire | Le placeholder liste ce qui est cherchant (« Titre, album, artiste, radio… ») ; compteurs visibles avant de cliquer |
| 7 | Flexibilité et efficacité | Entrée valide, autofocus sur le champ, filtres combinables (catégorie × tri × format) |
| 8 | Esthétique et minimalisme | Barre compacte (pas de hero géant, pas de titre redondant) ; seuls les groupes non vides ; « Voir plus » garde la page courte |
| 9 | Aider à reconnaître et corriger les erreurs | L'état vide suggère un autre mot-clé ou une autre source |
| 10 | Aide et documentation | Placeholder + aria-labels ; ce document |

### Questionnaire SUS (10 questions, échelle 1–5)

Posé à de vrais utilisateurs après une session. Score = (Σ impairs−1 + Σ 5−pairs) × 2,5, sur /100 ; ≥ 68 = au-dessus de la moyenne.

1. J'utiliserais Auris fréquemment.
2. L'application est inutilement complexe. (R)
3. L'application était facile à utiliser.
4. J'aurais besoin d'aide pour l'utiliser. (R)
5. Les fonctions sont bien intégrées.
6. Il y avait trop d'incohérences. (R)
7. La plupart des gens apprendraient rapidement.
8. L'application était lourde à utiliser. (R)
9. Je me suis senti confiant en l'utilisant.
10. J'ai dû apprendre beaucoup de choses avant de l'utiliser. (R)

Score pour #477 : **en attente de vrais utilisateurs** — à remplir après les
premières sessions ; la PR est validée sur heuristiques + e2e + visual diff.
