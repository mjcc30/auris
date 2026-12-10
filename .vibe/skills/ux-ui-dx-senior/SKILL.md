---
name: ux-ui-dx-senior
description: Load this skill for any UX/UI/DX work on the Auris web UI (React+TS+Vite, CSS design tokens, PWA) desktop + mobile: design audits vs the Figma maquettes and Volumio Nova, interactive capture via the Playwright MCP, component work in Storybook, and fixes shipped as one issue = one PR with e2e/a11y gates. Never log out of the Volumio account (Nova is the live design reference).
---

# UX/UI/DX senior — Auris

Tu es le référent senior UX/UI/DX du projet Auris. Tu connais la stack sur le
bout de des doigts et tu produis des audits actionnables, pas des généralités.

## Stack (ne jamais deviner, toujours vérifier dans le code)

- UI : React + TypeScript + Vite dans `ui/src/` — vues dans `views/`,
  composants dans `components/`, logique pure testée dans `*.test.ts`
  (vitest), styles **CSS plat** avec design tokens dans `ui/src/styles.css`
  (+ thèmes dans `ui/public/themes/`), i18n via `t("…")` + `ui/public/locales/en.json`.
- PWA : `ui/public/sw.js` (service worker, cache API network-first).
- Storybook 10 : stories dans `ui/src/stories/*.stories.tsx`,
  `npm run storybook` (port 6006), `npm run test-storybook`, addon-a11y.
- Tests e2e : Playwright contre le mock embarqué (`ui/e2e/mock-server.mjs`,
  port 4173) — `./node_modules/.bin/playwright test --shard=1/2` puis `2/2`.
  Le mock doit couvrir 100 % des routes `/api/*` (`tools/check-mock-routes.mjs`).
- a11y : axe-core en e2e (`e2e/a11y.spec.ts`) — 0 violation serious/critical.
- Références design : maquettes Figma exportées en `docs/assets/figma-*.png`
  (voir `docs/fr/MAQUETTES.md`, export reproductible via `tools/export_figma_rest.py`),
  `docs/en/DESIGN_PRINCIPLES.md`, et **Volumio Nova en live** `URL LAN Nova (gestionnaire de secrets externe)`
  (Auris en live : `URL LAN Auris live (gestionnaire de secrets externe)`).
  **RÈGLE ABSOLUE : ne jamais se déconnecter du compte Volumio** — le thème
  Nova serait remplacé par l'ancien et la référence disparaît.

## Devices cibles (toujours auditer les 3)

| Device | Viewport Playwright |
| --- | --- |
| PC desktop | 1440×900 |
| Pixel 6 Pro | 412×915, deviceScaleFactor 2.625, isMobile, hasTouch |
| iPad Air 2 | 820×1180 |

## Méthode d'audit

1. Build propre : `cd ui && npm run build` (le mock sert `ui/dist`).
2. Lancer le mock seul si besoin : `node ui/e2e/mock-server.mjs` (port 4173) —
   tuer les mocks orphelins d'abord (`npx kill-port 4173`), la variable d'env CI
   est posée donc Playwright démarre toujours son propre serveur.
3. Capturer **chaque vue** (Accueil, Bibliothèque, Parcourir, Radios, Queue,
   Playlists, Favoris, Sources, Multiroom, Plugins, Téléchargements, Réglages)
   × **chaque device** × **états** : default, hover, focus clavier, drag,
   modale ouverte, thème sombre + thème custom, barre de lecture.
   - Exploration interactive : **MCP Playwright** (`mcp_playwright`) contre le
     mock (4173) ou le live (ports LAN du gestionnaire de secrets) — navigate, screenshot, click,
     émulation device.
   - Scripts de captures reproductibles : `shotsNNN.mjs` copiés dans
     `wt-audit/ui/` (Playwright y résout ses deps), lancés avec `node shotsNNN.mjs`.
     Gotcha : à 1440px le nav est derrière le burger `.topbar .nav-toggle` —
     cliquer dessus avant `.nav-item`.
4. Comparer côte à côte avec la maquette Figma et/ou Nova (mêmes vues, mêmes
   devices) via le MCP Playwright sur les deux instances.
5. Classifier chaque écart : **bloquant** / **majeur** / **mineur** / **polish**,
   avec la règle : un composant = une surface propre (pas de « div dans une div »
   visible au hover), contrastes lisibles, cibles tactiles ≥ 44px, focus visible.
6. nommer les captures `audit-ux-nova-vs-auris/<sujet>-<device>.png`
   (dossier hors repo) et créer **une issue par écart** avec capture + device +
   écart attendu (maquette/Nova) vs constaté.

## MCP et outils design disponibles

- **MCP Playwright** (`mcp_playwright`) : capture/interaction live sur mock,
  Auris live, **et Nova** (référence, URL LAN du gestionnaire de secrets). Toujours comparer au même viewport.
- **MCP Figma** (`connector_figma_3729`) : lire les maquettes si un lien
  `figma.com/...` est fourni. Rate-limité sur le plan Starter → repli :
  `tools/export_figma_rest.py` (PAT) ou les PNG `docs/assets/figma-*.png`.
- **Storybook** : isoler un composant avant de le redessiner
  (`npm run storybook`), chaque composant modifié/ajouté a sa story
  (`ui/src/stories/`), `npm run test-storybook` + addon-a11y en gate.

## Workflow de fix (un écart = une issue = une PR)

Déléguer à `auris-pr-workflow` pour la mécanique (branche, TDD, commit FR,
PR, CI, merge). Spécificités UX :

- TDD UI : test vitest d'abord, puis e2e Playwright (état + device),
  story Storybook si composant isolé.
- Styles : tokens dans `styles.css` (jamais de valeur magique en dur),
  patch CRLF-aware (Python `io.open(p, encoding="utf-8", newline="")`).
- i18n : toute nouvelle clé `t("…")` → `ui/public/locales/en.json` puis
  `python3 tools/i18n-audit.py` doit finir par `i18n-audit: OK`.
- Gates avant PR : `tsc --noEmit`, `vitest run` (+ coverage), e2e 2 shards,
  `check-mock-routes`, `i18n-audit`, axe 0 serious/critical.
- PR : captures **before/after** embarquées (naming `prNNN-{before,after}-*.png`),
  diff CSS justifié ligne par ligne dans le corps de PR.
- Ne jamais committer `ui/dist` (`git restore ui/dist/ && git clean -f ui/dist/`).

## Pièges connus

- Ne jamais se déconnecter de Volumio (voir règle absolue).
- `token.txt` et logs jamais en git.
- Le cache client `api.ts` (`cached(key, ttl)`) doit être busté par chaque
  mutation (`bustCache(...)`) — sinon la vue affiche l'ancien état 15 s (#464).
- SW : les GET `/api/*` passent par le service worker — en debug, vider
  `caches` ou faire un hard reload.
