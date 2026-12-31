# Contribuer à Auris

Merci de votre intérêt. Ce projet suit une discipline stricte mais simple —
elle tient en quatre règles : **commits conventionnels, TDD, couverture, revue**.

## Signaler un bug (pour les utilisateurs comme pour les contributeurs)

Ouvrez une [issue « Bug report » guidée](https://github.com/mjcc30/auris/issues/new?template=bug_report.yml)
— ou le bouton **« Signaler un bug »** dans l'app (Réglages), qui pré-remplit
version, OS et sortie audio. Voir [docs/BUG_REPORTING.md](../en/BUG_REPORTING.md)
pour ce qui rend un rapport actionnable : étapes courtes de reproduction, logs
(`AURIS_LOG=debug auris serve 2>&1 | tee auris.log`, ou Réglages → Journaux dans
l'UI), version, OS, DAC, source et format du fichier. **Censurez toujours les
identifiants** (mots de passe NAS, tokens) dans les logs joints.
Faille de sécurité : [SECURITY.md](SECURITY.md), jamais d'issue publique.

## 1. Mise en place

```bash
git clone https://github.com/<vous>/auris.git && cd auris
cargo test            # tout doit passer avant de commencer
cargo install cocogitto cargo-llvm-cov   # outils de CI en local (optionnel)
```

## 2. Workflow

1. Choisissez un ticket sur le [kanban](../en/BOARD.md) (labels `good first issue` / `help wanted` pour démarrer).
2. Créez une branche nommée `type/court-desc` : `feat/lecture-smb`, `fix/seek-dsd`, `docs/api`...
   - **Refacto = branche dédiée** `refactor/<scope>` (ex. `refactor/ui-vues`), jamais directement sur `main`.
3. **TDD** : écrivez le test qui échoue, puis le code qui le fait passer (red → green → refactor).
   - Tout nouveau code logique dans `auris-core`, `auris-sources`, `auris-player`, `auris-store`, `auris-library`, `auris-web`, `auris-updater` doit arriver **avec** ses tests (`#[cfg(test)]` ou `tests/`).
   - **Refacto sans régression** : extraire la logique pure dans un module testable, le couvrir par des tests unitaires, puis déplacer le code ; les tests de non-régression (unitaires + e2e UI) doivent passer **avant et après** chaque commit. Exemples de référence : `crates/auris-player/src/queue.rs`, `crates/auris-web/src/util.rs`, `ui/src/player.ts`, `ui/src/queue.ts`.
   - `cargo test` doit être vert sur votre branche, sans exception.
4. Ouvrez une PR vers `main` (voir `.github/PULL_REQUEST_TEMPLATE.md`).

## 3. Commits conventionnels (obligatoire)

Convention de langue : **code, identifiants et commentaires en anglais** (job CI
`comments-en` en ratchet — les nouveaux fichiers doivent être 100 % anglais, voir #258),
**messages de commit en français**, chaînes UI via i18n (fr/en).

Format : `type(scope): sujet` — sujet en français ou anglais, impératif, < 72 caractères.

| Type | Usage |
|---|---|
| `feat` | nouvelle fonctionnalité |
| `fix` | correction de bug |
| `docs` | documentation seule |
| `style` | formatage (rustfmt) sans changement de logique |
| `refactor` | refactoring sans changement de comportement |
| `perf` | amélioration de performance |
| `test` | ajout/modification de tests seuls |
| `build` | dépendances, build, CI |
| `ci` | workflows GitHub |
| `chore` | tâche diverses |
| `revert` | annulation d'un commit |

Exemples : `feat(player): décodage DFF -> DoP`, `fix(web): 404 sur /api/cover/{id}`.

La CI vérifie chaque commit de la PR avec **cocogitto** (`cog check`). Un commit
non conforme bloque la fusion. En local : `cog check`, `cog bump --auto` pour
les versions.

## 4. Qualité & couverture

- `cargo fmt --check` et `cargo clippy --all-targets -- -D warnings` doivent passer (CI).
- **Couverture** : `cargo llvm-cov --lcov --output-path lcov.info` ; minimum **60 %**
  sur les crates non-UI, objectif 80 % sur `auris-core`. La CI publie le rapport en
  artifact, commente la PR, et **fait échouer le job sous le seuil** (`--fail-under-lines`).
- **Mutation testing** (filet de sécurité du refactor, #258) : `cargo mutants` tourne
  en CI (workflow `mutants.yml`) sur les crates modifiés par la PR, plus un run complet
  shardé chaque semaine. Le ratchet de score `tools/mutants-ratchet.py` fait échouer le
  job si le score de mutation d'un paquet passe sous la baseline commitée
  `tools/mutants-baseline.json`. En local : `cargo mutants -p auris-core --no-times` ;
  après un run accepté, régénérer la baseline avec
  `python3 tools/mutants-ratchet.py --out mutants.out --write`. Config : `.cargo/mutants.toml`.
- UI (`ui/`) : tests Vitest pour la logique d'état (lecteur, WebSocket) ; `npm test`.
  Couverture UI avec seuil en CI : `npm run test:coverage` (vitest, provider v8).
- **Tests e2e (BDD)** : `ui/e2e/*.spec.ts` écrits en `test.step("Given … / When … / Then …")`
  Playwright, en français — lisibles sans outillage `.feature`. On adopte Cucumber /
  playwright-bdd **uniquement** si des profils non-devs doivent éditer des scénarios
  `.feature` (décision actuelle : non). Lancer : `npm run test:e2e` (backend mock embarqué).
- **Storybook (#481)** : chaque composant de `ui/src/components/` (et `ui/src/Icon.tsx`)
  a au moins une story dans `ui/src/stories/*.stories.tsx` — titre
  `"1. Composants/<Nom>"`, `satisfies Meta<typeof Composant>`, états couverts par des
  play functions (`storybook/test` : `expect`, `within`, `userEvent`, `fn`) qui servent
  aussi de tests d'interaction. Lancer le dev server : `npm run storybook` (port 6006).
  Lancer les tests sur le build statique avec couverture :
  `npm run build-storybook && npx test-storybook --url http://127.0.0.1:6006 --coverage --coverageDirectory coverage/storybook --json --outputFile sb-results.json`
  (servir d'abord `storybook-static/` sur le port 6006). L'instrumentation est faite par
  `vite-plugin-istanbul` dans `.storybook/main.ts` (ne PAS utiliser
  `@storybook/addon-coverage` : son preset vite exclut `**/*.stories.*` et casse
  l'instrumentation des composants définis inline dans les stories). Accessibilité :
  l'addon a11y est en `test: "error"` (`ui/.storybook/preview.tsx`) donc le test-runner
  échoue sur toute violation axe, et le hook `postVisit` de `ui/.storybook/test-runner.ts`
  écrit un rapport axe JSON par story dans `ui/storybook-axe/`. En CI (job `storybook`),
  ces rapports + `coverage/storybook/coverage-summary.json` + `sb-results.json` sont
  publiés dans l'artifact `storybook-artifacts` ; le job `uxdx-score` en extrait
  `storybook-coverage.json` pour la moyenne avec la couverture vitest (entrée `coverage`
  du score, voir [UXDX-SCORE.md](UXDX-SCORE.md)).

## 5. Revue

- Une PR = un sujet. Pas de "tant qu'à faire".
- 1 approbation requise ; les mainteneurs mergent en **squash** (le message final
  reste un commit conventionnel grâce au titre de la PR — nommez-le en conséquence).
- Le ticket lié passe en `status/review` à l'ouverture, `status/done` à la fusion.

## 6. Plugins communautaires

Toute contribution de plugin doit être sous **licence compatible AGPL v3** et suivre
le manifeste de [docs/PLUGIN_SYSTEM.md](../en/PLUGIN_SYSTEM.md). Les plugins sont
déposés dans leur propre repo et référencés dans le registre communautaire.

## 7. Signaler un bug / une idée

Ouvrez une issue avec le template adapté (bug / feature / plugin). Pas de bug
de sécurité en public : voir [SECURITY.md](SECURITY.md).
