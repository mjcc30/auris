# HANDOFF.md — reprise après perte de session

**Règle d'or** : toute session d'agent (Vibe ou autre) sur ce dépôt commence par
lire ce fichier, et se termine en le mettant à jour (dernier commit de la
session). Ainsi, même si la session est perdue (compaction, crash, nouvelle
session ouverte ailleurs), l'état du projet se récupère avec `git pull` + ce
fichier — sans dépendre de la mémoire de l'agent.

## État au 2026-12-03 (après-midi) — main = `03a9947` + baseline mutants

- PR #260 mergée (`8242c38b`) : cargo-mutants en CI pour #258, inspiré de sensei-core — `.cargo/mutants.toml` (v27.1.0), workflow `mutants.yml` (job `scoped` sur PR/push crates/** = mutants des crates modifiés ; job `full` hebdo cron dimanche en matrice shardée 23 legs), ratchet de score `tools/mutants-ratchet.py` vs `tools/mutants-baseline.json` (tolérance 0.5 pt ; exit 2 de cargo-mutants toléré, c'est le ratchet qui échoue). Baseline mutants committée : auris-plugins 78.6 % (33/9), auris 33.3 % (28/56), auris-library 26.3 % (67/188), auris-core 77.6 % (439/127) — mesurés en local (cargo-mutants 27.1.0). Run complet toujours en arrière-plan (`/c/tmp/mutrun/log.txt`) : reste auris-updater (à remesurer proprement, run contaminé par un kill), auris-sources, auris-player, auris-web ; compléter la baseline avec `python3 tools/mutants-ratchet.py --out /c/tmp/mutrun/<crate>/mutants.out ... --write` puis commit. #258 : case cochée + commentaires.
- Gotcha cargo-mutants : `--in-place` incompatible avec `--jobs` ; sans config il scanne lentement — toujours lancer depuis la racine avec `.cargo/mutants.toml` présent. Un run tué en plein `--in-place` laisse le fichier muté (vérifier `git status`, restaurer).
- main poussé sur GitHub + GitLab. Prochain : finir la baseline mutants (library/core/sources/player/web), puis refactor crate par crate (#258) ou bugs #248/#245/#246/#247/#249.

## État au 2026-12-03 — main = `b826c68`

- PR #259 mergée (`b826c68`) : filets de sécurité pré-refactor pour #258 — CI `cargo test`/`clippy`/`cargo doc --workspace --no-deps` en `--locked`, `RUSTFLAGS=-D warnings` sur les tests, `RUSTDOCFLAGS=-D warnings` sur la doc ; nouveau job `comments-en` = `tools/lint-comments-en.py` en mode ratchet vs `tools/comment-lang-baseline.json` (2025 lignes accentuées / 128 fichiers). Règle : aucun fichier ne dépasse sa baseline, nouveaux fichiers 100 % anglais ; après chaque crate refactorisé+traduit, régénérer la baseline (`--write`). Convention de langue écrite dans AGENTS.md / CONTRIBUTING.md (EN+FR) : code+commentaires EN, commits FR, UI i18n. main poussé sur GitLab. #258 commentée, reste ouverte comme tracker.
- Prochaine session : commencer le refactor crate par crate (#258, couverture >= 60 %), et/ou bugs prioritaires #248 (perf UI), #245 (radio HLS ffprobe), #246 (archive.org), #247 (YouTube feed/trending). #249 Jamendo : parcours explore à structurer (albums/artistes/genres/playlists avec pochettes). Bugs ouverts : #244-#251. #252 Telegram = wontfix. #254 = bruit release.yml. #219/#220 restent `status/blocked`.

## État au 2026-12-02 (nuit) — main = `b4aaf96`

- Depuis 223759d : PR #255 (`e1cc540`, capture mobile supprimée du README + quick start Docker), PR #256 (`389962f`, fix docker : plus de mount cache sur /build/target — les runs CI 18aaa7b/223759d/7521251/e1cc540 échouaient avec `COPY --from=builder /build/target/release/auris: not found` à cause du cache-hit ; seuls registry+git restent montés), PR #257 (`b4aaf96`, fix rendu du bloc Docker dans le README : fence + continuations).
- Docker local : `docker builder prune` fait (cache empoisonné par un build racé), rebuild propre en cours au moment du log. CI docker pour 389962f/b4aaf96 in_progress — à vérifier : ce sont eux qui valident le fix avec le cache GHA.
- #252 Telegram fermée wontfix (hors scope, décision owner). #254 = bruit release.yml (runs failure 0 job à chaque push). Bugs ouverts : #244-#251.
- main poussé sur GitHub + GitLab à chaque merge. Prochaine session : vérifier runs docker 389962f/b4aaf96, puis #248 (perf UI) et #245 (radio HLS) en priorité.

## État au 2026-12-02 (soir) — main = `223759d`

- Merges : PR #243 (`18aaa7b`, Dockerfile label OCI `org.opencontainers.image.revision` via `GIT_REV` + caches BuildKit cargo, docker.yml passe le sha en CI, doc BUILD en/fr ; boucle locale testable : `docker build --build-arg GIT_REV=$(git rev-parse HEAD) -t auris:local .` puis `docker inspect` pour lire le commit) et PR #253 (`223759d`, **#234 fermée** : docs en dossiers `docs/en/` (primaire, servi à la racine) + `docs/fr/` (servi sous `/fr/`) via mkdocs-static-i18n 1.3.1 `docs_structure: folder` pinné dans pages.yml ; racine = 1 fichier EN par doc, miroirs FR dans `docs/fr/` exclus du site Pages ; `mkdocs build --strict` vert en local ; `site/` gitignoré).
- Docker local vérifié : `auris:local` rebuildé depuis main, conteneur `auris` up sur `4321->3000` (HTTP 200) ; le code embarqué = main (dernier commit `crates/` = `c63faf5`, antérieur au build image). `docker run` depuis Git Bash échoue (conversion MSYS de `/dev/snd`) → utiliser PowerShell ou `//dev/snd`.
- GHCR : run docker pour `1e71d3b` = **success** → tags `edge` + `sha-1e71d3b` publiés (package privé : `docker pull` = denied sans login). Runs edge pour `18aaa7b`/`223759d` en cours au dernier check. `latest` = toujours v0.8.0.
- CI : runs `release.yml` en `failure` (0 job) à chaque push de branche = bruit préexistant → ticket #254.
- Bugs remontés par mjcc30 (screenshots à attacher dans les issues) : #244 version tronquée UI, #245 radio HLS (ffprobe échoue sur m3u8 quortex), #246 archive.org « Chargement... » infini + lecture saccadée, #247 YouTube yt-dlp échoue sur feed/trending, #248 perf UI très lente, #249 Jamendo non structuré, #250 smoke tests sources live hors mock, #251 cargo introuvable PowerShell (PATH rustup). #252 (Telegram) fermée **wontfix** — hors scope Auris (décision owner).
- #219/#220 toujours en `status/blocked` (validation mjcc30) — ne pas débloquer sans lui.
- Prochaine session : trier #248 (perf) et #245 (radio HLS) en priorité, puis #246/#247 ; PRs ouvertes : aucune.

## État au 2026-12-01 (soir) — main = `e0fc85d`

- Merges de la session du soir : PR #231 (`f854173`, devkit plugin auris-devkit, ferme #230), PR #235 (`3b921f1`, doc build reproductible BUILD.md, ferme #232), PR #236 (`bb46629`, #216 tranche 2 — contraste WCAG AA testé sur dark/light), PR #237 (`71caff0`, 26 traductions .en.md, ferme #233), PR #238 (`e0fc85d`, #216 tranche 3 — audit axe-core e2e 0 violation serious/critical + contraste des packs aurora/classipod + correctifs ARIA).
- **PRs ouvertes : aucune.** Issues ouvertes : #216 (reste annonces lecteur d'écran #178 + parcours clavier documenté), #214, #215, #218, #178, #177, #171 + backlog ; #234/#219/#220 en `status/blocked` (validation mjcc30 — ne pas débloquer sans lui).
- Enfant `docs-en-translator` (issue #233) terminé et revu : 26 fichiers `.en.md` commités sur `docs/en-translations`, PR #237.
- Outillage : `axe-core` ajouté en devDep UI ; mock e2e sert `/api/packs/theme/{id}.css` ; 91 tests unitaires + 53 e2e Playwright + tsc OK sur main.
- Ancien état (2026-12-01 matin, main = `00b13b4`) :

- Derniers merges : PR #228 (HANDOFF + hooks anti-fuite + mémoire .vibe/, ferme #227), PR #224 (cohérence motion, ferme #217). Merges précédents de la
  session : #222 (#221 flake e2e shortcuts), #211 (#207 scrollbar thémée),
  #212 (#208 suppression fichier local/USB), #223 (#213 design principles v1).
- **PRs ouvertes : aucune.**
- **Dernier merge : PR #229 (commit `00b13b4`)** — slice #216 (aria-label + i18n de la PlayerBar) produite par une session agent fraîche sans contexte
  (branche `feat/ui/a11y-playerbar-labels`, commit `558e94b`) ; #216 commentée, laissée ouverte (reste : autres vues, contraste AA, focus, e2e clavier).
- **Test A/B session fraîche vs session courante (2026-12-01) : RÉUSSI.** Une session sans contexte, guidée uniquement par AGENTS.md/HANDOFF.md, a produit
  sur #216 un résultat strictement plus large et mieux testé que la session de référence (rendu réel `react-dom/server` + TDD rouge→vert, 29 clés i18n,
  pochette cliquable rendue focusable au clavier) : la connaissance déposée dans le dépôt suffit à égaler, voire dépasser, la session d'origine.
  2 tests de récupération indépendants (recovery-test-2/-3) ont retrouvé à l'identique projet, état, décisions et prochaine tâche.
- **Tickets en pause (`status/blocked`, validation de mjcc30 requise)** :
  #219 gouvernance + financement, #220 licence AGPL + services payants.
  Les PR #225/#226 de la session parallèle ont été fermées sans merge le
  2026-12-01 à la demande de mjcc30 (rendu non satisfaisant) — ne pas les
  ressusciter telles quelles.
- Backlog pre-v1 : #214 mode « Calme », #215 divulgation progressive,
  #216 audit a11y (**en cours** : branche ci-dessus = tranche PlayerBar ; reste : autres vues, contraste AA, focus, e2e clavier), #218 guides langage clair ; backlog plus ancien :
  #24 #25 #28 #34 #83 #150–#155 #157 #163 #171 #177 #178.
- Binaire local : `target/debug/auris.exe` rebuildé sur `7640521`. Avant tout
  `cargo build`, tuer les `auris.exe` en cours (`tskill <pid>`, voir
  `tasklist | grep auris`) sinon le link échoue avec « Accès refusé ».

## Workflow (résumé — détails dans AGENTS.md)

Issue → branche typée depuis `main` → checks locaux (clippy `-D warnings`,
`cargo test`, vitest, `npm run build` + Playwright, `tools/i18n-audit.py`) →
commit conventionnel FR avec trailers (`Generated by Mistral Vibe.` /
`Co-Authored-By: Mistral Vibe <vibe@mistral.ai>`) — **message dans un fichier,
`git commit -F`** (les backticks dans `-m` sont exécutées par bash) → push →
PR via script python dans `tools/` (reviewers `["mjcc30"]`, squash,
delete_branch, body `Closes #N` + trailers) → poll des check-runs
`GET /repos/mjcc30/auris/commits/{sha}/check-runs` (conclusion `skipped` = OK,
ne pas la compter comme échec) → merge squash → fermer l'issue → label
`status/done` → `git checkout main && git fetch origin -q && git reset --hard origin/main -q`
→ `git -c http.postBuffer=524288000 push gitlab main:main`.

## Secrets & helpers

- GitHub PAT : `/tmp/tok.txt` (si /tmp est vidé, le régénérer — scope `repo`).
- GitLab PAT : embarqué dans l'URL du remote `gitlab`
  (`git remote get-url gitlab`).
- Helpers python versionnés : `tools/*.py` (`create_pr*.py`, `merge*.py`) ;
  copies plus anciennes dans `~/Documents/GitHub/tmp/`.
- Logs CI en échec : télécharger le zip `actions/runs/{run_id}/logs` (les
  `actions/jobs/{id}/log` répondent 404).
- GitLab : projet id `89687218`, milestone v0.9.0 = id 8.

## Recette en cas de perte de session

1. `git fetch origin && git checkout main && git reset --hard origin/main`
2. Lire ce fichier + `git log --oneline -15`.
3. Lister les PRs ouvertes et les issues `status/blocked` via l'API GitHub.
4. `git status` doit être clean — restaurer toute modification locale parasite.
5. Reprendre au prochain ticket du backlog ci-dessus, ou relire le dernier
   objectif en cours (goal Vibe) si un goal est actif.

## Copie de secours

Une copie de ce fichier est aussi déposée dans le scratchpad de session
(`handoff.md`) — le consulter si celui-ci semble périmé.
## Mémoire longue durée (.vibe/)

Outils publics dans le dépôt (`.vibe/tools/`, `.vibe/README.md`) ; données
mémoire (`.vibe/memory/` : index, graphe, log) **gitignorées, local-only, jamais
pushées**, backup hors dépôt : `python3 .vibe/tools/memory_backup.py`. Recherche :
`python3 .vibe/tools/memory_search.py "..."`, graphe : `memgraph.py`. Rebuild :
`python3 .vibe/tools/memory_index.py` (smoke test en CI, workflow `memory.yml`).
Règle absolue : aucun secret dans git, même chiffré — secrets = gestionnaire externe.
Hooks locaux : `git config core.hooksPath .githooks` (pre-commit secrets, commit-msg
conventionnel, pre-push rescan).
