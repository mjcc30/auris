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

## Documentation de référence (à lire avant tout audit ou design)

- **Charte graphique** : `docs/fr/CHARTE_GRAPHIQUE.md` — identité, palette
  (`--bg #121212`, `--surface #181818`, `--accent #D4AF37`…), typographie
  (pile système Inter…), layout desktop (sidebar 280 px, grille 180 px,
  player bar 90 px), thèmes sombre/clair/accent custom, contrastes WCAG AAA.
- **Principes design** : `docs/en/DESIGN_PRINCIPLES.md` (+ `docs/fr/`) —
  chaque feature UI doit être justifiée contre cette liste dans la PR.
- **Maquettes Figma** : `docs/fr/MAQUETTES.md` + `docs/assets/figma-*.png`
  (export reproductible `tools/export_figma_rest.py`, MCP Figma rate-limité).
- **Spec Volumio/Nova** : `docs/en/SPEC_VOLUMIO.md` — Nova est la référence
  de look live (ne jamais se déconnecter du compte Volumio).
- **Spec produit** : `docs/en/SPECIFICATIONS.md`, `USER_STORIES.md`, `FEATURES.md`,
  `BOARD.md` (kanban), `BUG_REPORTING.md`, `adr/` (décisions d'architecture).
- **Composants canoniques** : Storybook (`ui/src/stories/`) = source de vérité
  visuelle, avec les tokens de la charte.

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
- **Avant chaque push de tout changement front** (obligatoire, sans exception) :
  `tsc --noEmit`, `vitest run`, e2e Playwright **complet** (`--shard=1/2` puis
  `--shard=2/2`), `check-mock-routes`, `i18n-audit`, axe 0 serious/critical.
  Aucun push tant qu'un seul de ces feux n'est pas vert.
- PR avec changement visuel : **vraies captures avant/après embarquées dans le
  corps de la PR** — pas de maquette, des screenshots réels de l'app buildée,
  prises via MCP Playwright (ou script `shotsNNN.mjs`), sur les **3 devices**
  (PC 1440×900, Pixel 6 Pro, iPad Air), naming
  `prNNN-{before,after}-<vue>-<device>.png` dans `audit-ux-nova-vs-auris/`.
  Le diff CSS est justifié ligne par ligne dans le corps de PR, chaque règle
  doit rester conforme à `CHARTE_GRAPHIQUE.md` (tokens, pas de valeurs en dur).
- **Merge : validation humaine obligatoire.** Aucun merge de PR touchant
  `ui/` sans l'accord explicite de mjcc30 après revue des captures
  avant/après — même si tous les check-runs sont verts. L'agent prépare la PR,
  résume les écarts corrigés avec les captures, et **attend** « merge » de
  l'utilisateur. (Règle aussi écrite dans AGENTS.md, gate de merge.)
- Ne jamais committer `ui/dist` (`git restore ui/dist/ && git clean -f ui/dist/`).

## Android / mobile réel (Android Studio + adb)

- **Android Studio** est installé sur le poste dev (install perso `~/android-studio/`) :
  Device Manager → AVD **Pixel 6 Pro** (API récente) pour valider le PWA en conditions
  réelles (Chrome embarqué, « Ajouter à l'écran d'accueil », plein écran, notif).
- **Pas de MCP Android Studio** dans nos connecteurs. Deux routes :
  1. **adb en direct via `mcp_rea`** (recommandé) : `list_adb_devices`,
     `capture_adb_screen` (screenshot PNG), `install_adb_package` (APK/TWA),
     `read_adb_logcat`, `start_adb_app` / `start_adb_activity`,
     `inspect_adb_display` / `inspect_adb_window` — c'est le **même bridge adb**
     que celui utilisé par Android Studio (SDK platform-tools).
  2. Le MCP embarqué d'Android Studio (Narwhal 2025.2+) s'il est activé dans l'IDE.
- Workflow mobile réel : lancer l'AVD Pixel 6 Pro → `list_adb_devices` → ouvrir
  l'URL LAN de l'app dans Chrome de l'émulateur → captures `capture_adb_screen` →
  comparer avec l'émulation Playwright (412×915). Ne jamais mettre d'IP LAN en git.
- Packaging Android (TWA/Capacitor) quand le besoin arrive : build via Android
  Studio, tests adb ci-dessus, captures embarquées dans la PR comme pour le web.

## Pièges connus

- Ne jamais se déconnecter de Volumio (voir règle absolue).
- `token.txt` et logs jamais en git.
- Le cache client `api.ts` (`cached(key, ttl)`) doit être busté par chaque
  mutation (`bustCache(...)`) — sinon la vue affiche l'ancien état 15 s (#464).
- SW : les GET `/api/*` passent par le service worker — en debug, vider
  `caches` ou faire un hard reload.
