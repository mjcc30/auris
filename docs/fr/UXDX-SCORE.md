# Score UX/UI/DX — ratchet de qualité front (#479)

Auris mesure son front avec un **score composite 0–100**, imposé par un
ratchet en CI. 100 % self-hosted : aucun SaaS payant, tout tourne sur les
runners GitHub Actions, GitHub Pages et git lui-même (voir
[Runners auto-hébergés](RUNNERS.md) pour le pool de secours).

Il n'existe pas d'outil « score UX » tout fait — ce score est construit sur
des briques mesurables (axe-core, Web Vitals, couverture vitest, taille du
bundle, couverture e2e) plus la couche humaine (heuristiques Nielsen + SUS),
documentée mais volontairement **hors CI** (#482).

## Formule

```
global = 0,4 * UX + 0,3 * UI + 0,3 * DX
```

| Catégorie | Poids | Entrées (chacune 0–100) |
| --- | --- | --- |
| UX | 0,4 | violations axe (pondérées par impact), erreurs console/page, libellés visibles dupliqués par vue, Web Vitals (LCP/INP/CLS), overflow horizontal par vue (412px + 1600px) |
| UI | 0,3 | diff visuel vs main (% de pixels modifiés par vue, #478), bundle premier écran (octets gzip, budget #177) |
| DX | 0,3 | couverture vitest (stmts/branches/functions/lines), % de vues avec un spec e2e dédié, audit i18n OK, ratchet commentaires-EN OK |

Pénalités : axe critical 10 / serious 5 / moderate 2 / minor 1 point par
violation ; erreur console 10 ; libellé dupliqué 5 ; vue en overflow 20.
Les Web Vitals sont linéaires entre les seuils « good » et « poor » (LCP
2500/4000 ms, INP 200/500 ms, CLS 0,1/0,25). Le bundle est linéaire entre
250 ko (100) et 400 ko gzip (0).

Une **entrée manquante vaut 0 et est signalée `missing`** dans le rapport —
jamais un crash. C'est ainsi que le score a démarré avant l'arrivée de chaque
producteur (ex. `visual-diff.json` avant #478).

## Artifacts (entrées JSON)

Produits par `ui/e2e/uxdx.spec.ts` (axe/console/labels/perf/overflow), le run
de couverture vitest, `tools/bundle-budget.py --json`, `tools/i18n-audit.py`
et `tools/lint-comments-en.py`, uploadés comme artifacts CI `uxdx-artifacts`
et `coverage-summary` dans `ui/uxdx-artifacts/` :

| Fichier | Format |
| --- | --- |
| `axe.json` | `{"screens":[{"name":str,"violations":[{"id":str,"impact":str}]}]}` |
| `console.json` | `{"views":[{"view":str,"errors":[str]}]}` |
| `labels.json` | `{"views":[{"view":str,"duplicates":[{"text":str,"count":int}]}]}` |
| `perf.json` | `{"lcp_ms":float,"inp_ms":float,"cls":float}` |
| `overflow.json` | `{"views":[{"view":str,"overflow":bool}]}` |
| `visual-diff.json` | `{"threshold_pct":float,"views":[{"view":str,"pct":float}]}` — publié sur la branche `pr-screenshots` par le workflow PR screenshots (#478, voir [UI-REVIEW.md](UI-REVIEW.md)) ; récupéré par le job `uxdx-score`. Absent = ignoré par le ratchet |
| `bundle.json` | `{"first_screen_gzip_bytes":int}` |
| `coverage.json` | `coverage-summary.json` (forme `total`) de vitest, ou pourcentages à plat |
| `i18n.json` / `comments-en.json` | `{"ok":bool}` |

## Ratchet

`tools/uxdx-baseline.json` contient le score accepté (global, catégories et
par entrée). Le ratchet est **par entrée** : le job CI `uxdx-score` échoue si
une entrée passe sous `baseline - bruit - tolérance`. Les entrées
déterministes (coverage, views-e2e, bundle, labels, overflow, i18n,
comments-en) ont une marge de 0 ; les entrées dépendantes du runner CI (axe,
console, perf) ont une marge (`NOISE` dans `tools/uxdx_score.py` : axe 10,
console 30, perf 10 points), et visual-diff a une marge de 15 (1 vue sur ~7
au-delà du seuil = bruit de timing d'animation), pour que le bruit CI ne bloque
pas, seules les vraies régressions bloquent. Une entrée **absente** (ex :
`visual-diff.json` non publié pour cette PR) est ignorée par le ratchet et
signalée `missing` dans le rapport. Le job poste le
tableau du score en commentaire de PR même en cas d'échec, puis échoue via un
fichier marqueur (`.uxdx-regression`) :

```
python3 tools/uxdx_score.py --artifacts ui/uxdx-artifacts --dist ui/dist \
    --views-dir ui/src/views --specs-dir ui/e2e \
    --baseline tools/uxdx-baseline.json --report uxdx-report.md \
    --history tools/uxdx-history.jsonl --ratchet-history
```

Les entrées déterministes sont aussi comparées au dernier score de `main`, lu
sur la branche `uxdx-history` (#1205), sur les PR comme sur `main` : une baisse
est rouge avant la fusion, et le commentaire de PR nomme l'entrée, le commit de
`main` et les deux chiffres. Si cette branche ne peut pas être récupérée, une PR
n'est comparée qu'à la baseline. `--write` ne lève pas cette comparaison : une
baisse voulue reste rouge tant que l'historique n'est pas corrigé à la main.

Régénérer la baseline après un changement accepté (même pattern que
`tools/mutants-ratchet.py`) :

```
python3 tools/uxdx_score.py --write
```

À chaque PR, le job poste le tableau du score en commentaire de PR ; sur
`main`, il ajoute une ligne à l'historique, poussée par `github-actions[bot]`
sur la branche de données `uxdx-history` (jamais sur `main`, protégée, #648)
pour suivre la tendance dans git. `tools/uxdx-history.jsonl` du dépôt ne sert
qu'à amorcer cette branche la première fois.

Le scorer est en Python stdlib avec tests unitaires :
`python3 -m unittest discover -s tools -p 'test_*.py'`.

## Ratchet de couverture (en parallèle)

Les `coverage.thresholds` de `ui/vite.config.ts` sont un plancher grossier :
35/35/25/35 % (statements/branches/functions/lines), un peu sous les
37,0/41,1/27,3/40,2 % mesurés quand il a été posé (#1203) — le ratchet fin par
entrée est celui décrit plus haut.

## Baseline initiale

Amorcée le 2026-12-11 : **global 74,14** (UX 97,0 ; UI 50,0 — `visual-diff`
absente jusqu'à #478 ; DX 67,8 — couverture 9,6 %, 8/13 vues avec un spec e2e).
