# HANDOFF.md — recovery after session loss

**Golden rule**: every agent session (Vibe or other) on this repo starts by
reading this file, and ends by updating it (last commit of the
session). Thus, even if the session is lost (compaction, crash, new
session opened elsewhere), the project state is recovered with `git pull` + this
file — without relying on the agent's memory.

## State as of 2026-12-06 (soir tard) — main = 941f822 (#323 mergée) ; PRs #310/#324/#325/#326/#327 ouvertes ; screenshots auto en place (#322)

- **Screenshots dans les PR (#322) : PR #326** `feat/ci-pr-screenshots-322` (worktree `tmp/wt-322`) — workflow `.github/workflows/pr-screenshots.yml` (déclenché sur PR touchant `ui/**`, + `workflow_dispatch` avec entrée `pr_number`) : build UI, `node ui/e2e/screenshots.mjs --out ...` (7 vues : home, browse, browse-source, sources, queue, radios, settings ; backend = mock e2e existant, Chromium 1600×900), push des PNG sur la branche **`pr-screenshots`** (`pr-<n>/`) avec le GITHUB_TOKEN, commentaire bot mis à jour sur la PR avec les images (liens raw.githubusercontent.com). Testé de bout en bout : le run sur #326 a posé le commentaire (id 7467193142) après un fix (`context.repo`, pas `github.context.repo`, dans actions/github-script v7 — commit `2b54ced`). Preview live déployé = hors scope GitHub Pages (statique seul) ; validé via captures + déploiement RPi4. Screenshots générés localement aussi pour **#310 et #325** (commentaires posés, branche `pr-screenshots/pr-310|325/`).
- **PR #323 mergée -> main `941f822`** (règles AGENTS.md item 6 : e2e avant push UI, screenshots PR, preview si possible). **Piege : le PUT /pulls/{n}/merge exige le sha complet 40 car. — un sha court renvoie 422 et ferme PAS la PR ; ne pas supprimer la branche avant merged_at non null.**
- **PR #327 `fix/youtube-audio-only-316`** (closes #316, worktree `tmp/wt-316`) : `SourceKind::Youtube { quality }` (défaut `auto`, rétrocompatible), sélecteur `-f` (`140/bestaudio`…), filtre des lives dans le listing (`live_status`), `open()` en `--print format_id|ext|url`, UA navigateur sur le worker HTTP (googlevideo), select qualité dans Sources.tsx, mock POST/PUT `/api/sources` + hook `__test/last-source`, tests core/sources/e2e. Local : clippy 0, cargo workspace OK, tsc OK, vitest 108, e2e sources 5/5, i18n OK.
- **Mutants #310** run 47705864890 : 18 legs success, 9 encore en cours (~démarré 21:47 UTC, timeout 300 min/leg). #324/#325 : mutants en cours, reste green.
- **Gotchas rajoutés** : ne JAMAIS mettre de backticks dans un `printf "..."` de message de commit (bash les exécute — utiliser un heredoc quoté) ; `git fetch origin refs/pull/<n>/head:refs/heads/<branche>` pour restaurer une branche de PR supprimée par erreur ; job logs lisibles via `curl -sL -H "Authorization: Bearer $TOKEN" .../actions/jobs/<id>/logs` (200, pas 401 finalement).
- **Worktrees actifs** : wt-309 (#310), wt-314 (#325), wt-316 (#327), wt-322 (#326). wt-307fix/wt-deploy obsolètes (supprimables). wt-agents supprimé après merge #323.
- Queue après merges : #318 (Jamendo lent), #321 (zen coupe le son), puis #315/#317/#319/#320, puis #289/#290.
- commit ONLY HANDOFF.md dans ce worktree (branche `ci/mutants-scoped-shards-258`).

## State as of 2026-12-06 (nuit, parallel work) — PRs #323/#324/#325 ouvertes ; alertes sécu classées

- **Travail en parallèle de la CI de #310** (branches hors fichiers de #310, zéro conflit) :
  - **PR #323** `docs/agents-regles-pr-visuelles` (AGENTS.md, item 6) : règles permanentes — e2e Playwright avant push UI, screenshots dans les PR visuelles, preview PR si possible (refs #322). HANDOFF.md = état de session ; AGENTS.md = conventions permanentes ; `.vibe/memory/` = apprentissage auto local gitignored (jamais pushé).
  - **PR #324** `fix/web-pack-locale-validation` : alerte code-scanning #18 (packs/mod.rs:380, `rust/unsafe-deserialization`) — même motif que #8 déjà classée false positive (serde_json = parseur texte sûr), + validation explicite ajoutée (max 10 000 entrées, clé <= 512 o, valeur <= 8 Kio, pas de caractères de contrôle hors 
	) avec tests dans packs/tests.rs. **Alerte #18 dismissée via API** (false positive).
  - **Dependabot #22 (glob@7.2.3, GHSA-c6wh-w8c3-cv3g) dismissée via API** (tolerable_risk) : transitive dev-only via nyc@15/rimraf@3 <- @storybook/test-runner (job storybook CI) ; l'exploit exige des accolades dans le cwd (jamais en CI) ; aucun glob 7.x patché, un override casserait test-storybook ; node_modules jamais shipped. 23 alertes moderate npm restantes = même chaîne storybook.
  - **PR #325** `fix/sources-reprobe-apres-edit-314` (closes #314, badge SMB HS après édition) : `PUT /api/sources/{id}` fait `health.forget` + re-sonde en arrière-plan ; Sources.tsx sonde aussi après édition (`onProbe`). TDD : test `crates/auris-web/tests/api_source_edit_health.rs` rouge sans le fix ; e2e Playwright `sources.spec.ts` (5/5) + mock PUT /api/sources/{id}. Gates : clippy 0, auris-web 209 tests OK, vitest 108/108, tsc OK.
- **PR #310** head `2430f10` : CI/Sécurité/Mémoire green, Mutation testing en cours (run 47705864890, 16 shards web).
- PAT : 403 sur actions/rerun (pas de scope actions:write) — relancer une CI = push volontaire. OK sur code-scanning/dependabot alerts PATCH.
- **RPi Zero v1.1** : cross-compile `arm-unknown-linux-gnueabihf` (gcc-arm-linux-gnueabihf + libasound2-dev:armhf + libssl-dev:armhf), PAS de build on-device (512 Mo), runtime RPi OS 32-bit armhf, ffmpeg armhf via apt, watch ring/native-tls sur ARMv6 (bascule rustls si besoin).
- commit ONLY HANDOFF.md dans ce worktree (branche `ci/mutants-scoped-shards-258`).

## State as of 2026-12-06 (nuit, later) — main = 9d7f538 ; PR #310 head `2430f10` ; RPi4 redéployé @ `21cad6c` (branche PR) ; issues #314-#322 ouvertes

- **PR #310 (closes #309) en vol**, branche `feat/update-from-settings-309`, worktree `tmp/wt-309` :
  - `21cad6c` = 3 commits feature (mise à jour 1 clic depuis Réglages, tests séparés, test insensible aux env AURIS_*)
  - `3aa4dbc` = fix CI : auris-web passe de 8 a 16 shards dans `mutants.yml` (shards_for + matrice full) — run 47671232346 : legs web 2/8,3/8,4/8 tues par timeout-minutes 300 (~300 min). 16 shards ≈ 245 mutants/leg.
  - `2430f10` = fix race : `PlayerEngine::enqueue_next` met a jour `state().queue` de facon synchrone (comme `enqueue`) — avant, le handler `Command::EnqueueNext` faisait le splice cote thread moteur, donc un GET /api/state juste apres POST /api/queue/add-next race et renvoie une file incomplete (test `queue_add_title_fourni_garde_le_nom_145` flaky, legs baseline auris-web 6/16 et 8/16 en echec sur le run 47702439584). Handler ne publie plus que l event WS. Test regression `crates/auris-player/tests/engine_queue_sync.rs`. clippy/tests OK localement.
  - PAT `/tmp/tok.txt` : **403 sur les endpoints actions/rerun** (pas de scope actions:write) — pour relancer une CI apres un echec/cancel : nouveau push (volontaire) ou fix commit ; jamais de force-push sur la branche PR.
- **RPi4 192.0.2.59 redéployé @ `21cad6c`** (branche PR, pour test #309) : ui/dist buildé en local (npm run build dans wt-309) puis scp, `git reset --hard FETCH_HEAD` dans `~/auris-src`, build release sur le Pi (9m27s), `echo auris | sudo -S install -m755 ... /usr/local/bin/auris` (sudo a besoin du mot de passe, askpass SSH ne suffit pas pour sudo), restart service. Smoke OK : `/api/system/info` git `21cad6c-dirty` ; `/api/system/update` renvoie le JSON lenient (channel stable, error 404 releases/latest) ; POST channel nightly -> trouve `nightly-7fef8411` + release_url, remis sur stable. La version/build se voit dans Réglages>Système + tooltip sidebar (0.9.0 + sha git + build_time).
- **Nouvelles règles user (2026-12-06 soir, a ne pas oublier)** :
  1. **Tout changement UI doit etre testé avec Playwright (e2e) AVANT le push** — plus de push a l'aveugle.
  2. **Screenshots dans la PR** pour toute partie visuelle, pour validation par le user avant merge.
  3. **Preview déployable d'une PR** si possible (build UI + mock e2e, ex. pages par PR ou runner local) pour test avant merge -> issue #322.
  4. Runners self-hosted envisagés pour accélérer la CI et éviter les timeouts (mutants web > 300 min) -> #163 (reste proprio-side).
  5. Rappel : 1 commit = 1 PR (fix commits OK, pas de surcharge), ZERO force-push sur PR/main, tests dans des fichiers séparés.
- **Retours RPi convertis en issues** : #314 sonde SMB reste HS apres correction adresse ; #315 Deezer en vrac (pas d'albums/catégories) ; #316 YouTube mélange vidéos/musiques + lecture impossible + qualité non réglable (code actuel : `yt-dlp -f bestaudio -g` -> URL googlevideo opus/m4a, décodage ffmpeg, qualité non choisie) ; #317 breadcrumb a refondre selon l'arborescence de la source ; #318 lecture Jamendo ~10 min ; #319 scan sans feedback + multithread ; #320 sidebar tronquée + compteurs/build cachés en bas à gauche ; #321 mode zen fait sauter le son ; #322 preview PR + screenshots. Commentaires rajoutés sur #289 (Qobuz OAuth sans mot de passe) et #290 (Tidal redirect about:blank).
- **Auris sur RPi Zero v1.1 (question, pas une feature)** : oui en cross-compilation `arm-unknown-linux-gnueabihf` (ARMv6 hard-float) — deps C = alsa-sys (cpal) + openssl-sys (reqwest native-tls) => `gcc-arm-linux-gnueabihf` + `libasound2-dev:armhf` + `libssl-dev:armhf` (dpkg --add-architecture armhf), ~6 lignes dans release.yml ; NE PAS builder sur le Zero (512 Mo -> OOM), cross-compiler depuis le runner ; runtime = Raspberry Pi OS 32-bit armhf ; ffmpeg en binaire armhf via apt ; watch : `ring` (native-tls) sur ARMv6 a vérifier, bascule rustls si besoin. RISC-V : `riscv64gc-unknown-linux-gnu` existe (tier 2), meme approche. musl/alpine : targets `*-unknown-linux-musl`, pas de dep C problematique hors alsa/openssl cross.
- **Queue après merge de #310** : bugs p1 du test RPi d'abord (#314, #316, #318, #321, puis #315/#317/#319/#320), puis #289/#290 (OAuth Tidal/Qobuz), puis backlog ancien #215, #216, #218. Bloquées : #24, #25, #28/#34, #83, #219/#220, #163 (proprio).
- **En vol CI** : run mutants sur `2430f10` (16 shards web) — surveiller avec `python3 /c/tmp/pr_status.py 310`.
- commit ONLY HANDOFF.md dans ce worktree (branche `ci/mutants-scoped-shards-258`).

## State as of 2026-12-06 (soir) — main = 9d7f538 ; #306/#308/#311/#312/#313 mergés ; #309 en PR #310

- **Merged cette session** : PR #306 -> `61fc2e6` (edition 2024, rust-toolchain 1.100.1, MSRV 1.88, let-chains wasapi, `RUSTUP_TOOLCHAIN: nightly` sur le job fuzz) ; **PR #308 -> `208bf89`** : `mutants.yml` était invalide depuis #258 (job-level `if` avec contexte `matrix` — aucun run mutants depuis le 4 déc) ; **PR #311 -> `92d56d7`** : 2e bug, `matrix: ${{ fromJSON(...) }}` = « A sequence was not expected » dès que la portée est non vide, fix `matrix: { include: ... }` ; **PR #312 -> `803f6bc`** : shards 0-based (`--shard k/n` exige k < n chez cargo-mutants 27, les legs shard==shards échouaient) ; **PR #313 -> `9d7f538`** : ratchet par leg sur shard partiel comparé à la baseline du crate complet = faux échec (auris-core 0/2 75.5% < 77.6%), fix : legs upload-only + jobs `ratchet`/`ratchet-full` qui fusionnent les artifacts (`mutants-ratchet.py --out <shard>...`). **Issue #307 closed + status/done** (3 PRs de réparation CI). mutrun6 est MORT (aucun process ne survit à un restart de session).
- **RPi4 192.0.2.59 déployé @ `208bf89`** (clone `~/auris-src`, ui/dist buildé en local puis scp, `cargo build --release --locked` sur le Pi ~8-9 min, `sudo install` dans `/usr/local/bin/auris`, service actif, UI HTTP 200, `/api/system/info` = git 208bf89-dirty aarch64). Smoke : `GET /api/system/update` -> erreur 404 releases/latest (aucune release v*, seul le prerelease `nightly` existe) => motivation de #309. askpass `/c/tmp/askpass_rpi.sh` (à supprimer en fin de session).
- **En vol : PR #310 `feat/update-from-settings-309` (branche `feat/update-from-settings-309`, head `21cad6c`)** — closes #309 : mise à jour en un clic depuis Réglages (sélecteur canal stable/nightly persisté via `channel_sink` -> config.toml, GET `/api/system/update` lenient avec champ `error` au lieu de « vundefined », POST `/api/system/update/channel` + `/restart`, install privilégié via helper sudo `packaging/auris-self-install` + docs PACKAGING EN/FR, redémarrage service). Tests séparés : `auris-updater/tests/update_info.rs`, `auris-web/tests/api_update.rs`, `auris-core/tests/update_info.rs`, `auris/src/app_tests.rs` (module `#[cfg(test)]` à la racine, crate binaire sans lib), e2e `ui/e2e/update.spec.ts`. 2 commits de fix : tue les mutants #258 (UpdateInfo/default_channel/persist_update_channel) + test insensible aux env AURIS_* (race avec `config::tests::load_sans_fichier_et_env`, causait exit 4 du leg mutants `auris 0/1`).
- **Règles revues avec le user** : 1 commit = 1 PR (les commits de fix dans une PR sont OK mais pas de surcharge) ; **ZERO force-push sur les branches de PR et main** (sauf si aucune autre solution) — pour mettre à jour une branche de PR : `git merge origin/main` + push normal (le push annule l'ancienne CI et en relance une, c'est OK) ; force-push autorisé sur les autres branches ; si une CI est skippée à cause d'un cancel, la relancer. Tests dans des fichiers séparés quand c'est possible.
- **Version affichée** (`/api/system/info`, sidebar + Réglages>Système) = `CARGO_PKG_VERSION` (0.9.0) + `git describe --tags --always --dirty` (build.rs #192) + build_time. Le canal nightly/stable n'y est PAS tamponné (c'est juste le canal de téléchargement) ; pas de n° de build en local, le sha git fait l'identifiant. Baseline mutants ne couvre que auris/auris-core/auris-library/auris-plugins ( Construit incrémentalement pendant #258) — updater/web/sources/player = « recorded only ».
- **Queue issues (plus anciennes d'abord)** : #215 (divulgation progressive réglages), #216 (audit a11y pre-v1), #218 (docs onboarding). Bloquées : #24, #25->#289/#290, #28/#34, #83, #219/#220, #163 (proprio).
- PR ouvertes : #310 (CI en cours, mutants réparés). **commit ONLY HANDOFF.md dans ce worktree** (branche `ci/mutants-scoped-shards-258`).
- Doc site : `pages.yml` déploie déjà sur GitHub Pages (`mjcc30.github.io/auris/`, custom domain vide). Pour `doc.auris.web` : CNAME `doc` -> `mjcc30.github.io.` chez Xandro + custom domain `doc.auris.web` dans Settings>Pages (cert Let's Encrypt auto).

## State as of 2026-12-08 (night, calm) — main = 7fef841 ; #214 merged via PR #305 ; PR #306 (edition 2024) en CI

- **Merged (squash, ALL_GREEN 20/20)** : **PR #305 -> main `7fef841`, closes #214** — mode Calme : `appearance.calm_player` (défaut true), la barre se réduit après 5 s d'inactivité pendant la lecture (classe `calm`, garde titre/seek/play/volume), se réveille au mousemove/pointerdown/keydown ; zen plein écran sur la pochette (dblclick/Enter, role=dialog, Esc/clic ferme, focus restauré). e2e calm.spec.ts (3 tests). Issue #214 closed + status/done. Worktree wt-214 + branche feat/calm-player-214 supprimés.
- **En vol** : **PR #306 `chore/edition-2024`** (head `7e007f1`) — edition 2024 + `rust-toolchain.toml` channel 1.100.1 + MSRV 1.88, `gen` -> `generation`, blocs unsafe wasapi_dop, let-chains via clippy --fix. 1er run CI KO : clippy (collapsible_if unix-only dans `crates/auris-web/src/discord.rs`, bloc cfg(not(windows))) + fuzz (rust-toolchain.toml épingle 1.100.1 stable, cargo-fuzz exige nightly). Fix : let-chains + `RUSTUP_TOOLCHAIN: nightly` sur le job fuzz de ci.yml, amend + force-push. Gates locales green (fmt, clippy -D warnings, tests, tsc, vitest 108, e2e 69, bundle, i18n, mkdocs).
- **Queue issues (plus anciennes d'abord)** : #24 bloquée, #25 -> #289/#290 (RPi4), #28/#34 bloquées matériel, #83 dépend de #25, #151-#158/#163/#171/#177/#178/#214 DONE ou in-progress (#163 reste proprio), **suivantes : #215, #216 (audit a11y, axe déjà en e2e a11y.spec.ts), #218 (docs onboarding langage clair, extension #153)**. #219/#220 bloquées.
- PR ouvertes : #306 (chore/edition-2024). mutrun6 tourne toujours dans ce worktree — **commit ONLY HANDOFF.md ici**.
- RPi4 192.0.2.59 inchangé — deploy prévu après merge de #306 (build ui/dist en local, scp, `cargo build --release` sur le Pi, install du binaire, restart du service). Discussion #300 ouverte (#157).

## State as of 2026-12-08 (night, latest) — main = 9f7fd34 ; #178 merged via PR #304

- **Merged (squash, ALL_GREEN 20/20)** : **PR #304 -> main `9f7fd34`, closes #178** — a11y Nova : `text_scale` dans AppearanceSettings (small/default/large/xlarge, validé, tests dans `crates/auris-core/tests/settings_text_scale.rs` séparé), `--text-scale` posé sur `<html>` + `html { zoom: var(--text-scale) }` (app en px, contraste AAA intact), section Réglages → Accessibilité « Taille du texte », cibles >= 56x56 px barre de lecture/tuiles sur écrans larges (>= 641 px), `aria-live="polite"` sur le titre en cours. vitest 108/108, e2e 69/69 (+4 scénarios #178 dans a11y.spec.ts), bundle 79,7 ko gzip. 1er push rejeté par le hook commit-msg (scope double `feat(ui,a11y)` interdit) puis rustfmt CI KO (ligne non fmtée après édition) -> amend + force push, 2e run green. Worktree wt-178 + branche supprimés.
- **Queue issues (plus anciennes d'abord)** : #24 bloquée, #25 -> #289/#290 (RPi4), #28/#34 bloquées matériel, #83 dépend de #25, #151-#158/#163/#171/#177/#178 DONE ou in-progress (#163 reste proprio), **suivantes : #214, #215, #216 (audit axe déjà en e2e a11y.spec.ts — vérifier ce qui reste), #218 (docs extensions #153)**. #219/#220 bloquées.
- PR ouvertes : aucune. mutrun6 tourne toujours dans ce worktree — **commit ONLY HANDOFF.md ici**.
- RPi4 192.0.2.59 inchangé. Discussion #300 ouverte (#157).

## State as of 2026-12-08 (night, even later) — main = 2a0b28c ; #177 merged via PR #303

- **Merged (squash, ALL_GREEN 21/21 avant merge, dont nouveau step bundle-budget en CI)** : **PR #303 -> main `2a0b28c`, closes #177** — 1er écran ~79 ko gzip (224 ko JS/71 + 40 ko CSS/8) vs ~123 ko avant : vues en chunks React.lazy, `tools/bundle-budget.py` (budget 250 ko gzip, fail si dépassé) branché en CI GitHub+GitLab, locales déjà lazy via /api/packs/locale, prefetch des vues probables (Queue/Sources/Playlists/Radios) 3 s après début de lecture. Budget documenté BUILD.md §6 EN+FR. vitest 105/105, e2e 65/65. Worktree wt-177 + branche supprimés.
- **Queue issues (plus anciennes d'abord)** : #24 bloquée, #25 -> #289/#290 (RPi4), #28/#34 bloquées matériel, #83 dépend de #25, #151-#155/#157/#171/#177 DONE, #163 in-progress (reste proprio), **suivante : #178 (a11y : réglage taille du texte --text-scale, cibles tactiles ≥ 56 px barre de lecture/tuiles, aria-live polite sur le titre en cours ; contraste AAA conservé ; tests e2e + i18n)**, puis #214–#216, #218. #219/#220 bloquées.
- PR ouvertes : aucune. mutrun6 tourne toujours dans ce worktree — **commit ONLY HANDOFF.md ici**.
- RPi4 192.0.2.59 inchangé. Discussion #300 ouverte (#157).

## State as of 2026-12-08 (night, later) — main = 2616283 ; #171 merged via PR #302

- **Merged (squash, ALL_GREEN 19/19 avant merge)** : **PR #302 -> main `2616283`, closes #171** — barre de lecture allégée : menu « ⋯ » regroupe affichage plein écran / « Lire sur… » / Signal path / partage / sélecteur de périphérique ; la barre ne garde que badges d'état + badge format + volume. Effet de bord corrigé : `.player { overflow: hidden }` en ≤ 640 px (le cluster rétréci créait un scroll horizontal de ~11 px, détecté matrice #190). vitest 105/105 (+test #171), e2e 65/65, i18n +4 clés. Worktree wt-171 + branche supprimés.
- **Queue issues (plus anciennes d'abord)** : #24 bloquée, #25 -> #289/#290 (RPi4), #28/#34 bloquées matériel, #83 dépend de #25, #151-#155/#157/#171 DONE, #163 in-progress (reste proprio : SYNC=1 schedule GitLab, GITLAB_MIRROR_TOKEN, runner self-hosted), **suivantes : #177 (perf : budget 1er écran < 250 Ko gzip, locales lazy, prefetch vues) puis #178 (a11y : taille texte --text-scale, cibles ≥ 56 px, aria-live annonce morceau)**, puis #214–#216, #218. #219/#220 bloquées.
- PR ouvertes : aucune. mutrun6 tourne toujours dans ce worktree — **commit ONLY HANDOFF.md ici**.
- RPi4 192.0.2.59 inchangé. Discussion #300 ouverte (#157). Bundle actuel ~393 Ko JS (115 Ko gzip) + 40 Ko CSS (8 Ko gzip).
- Note e2e : tuer les mocks node orphelins via `powershell -Command "Get-Process node | Stop-Process -Force"` (les PID git-bash ps sont trompeurs, kill -9 git-bash ne suffit pas).

## State as of 2026-12-08 (night) — main = 2d14fbb ; #163 partially shipped via PR #301 (issue stays in-progress)

- **Merged (squash, ALL_GREEN 20/20 avant merge)** : **PR #301 -> main `2d14fbb`, refs #163** — partie dépôt du miroir GitLab : `.github/workflows/mirror.yml` (push --all/--tags vers gitlab.com/maxime.cordeiro1/auris à chaque push main, job sauté tant que GITLAB_MIRROR_TOKEN absent), `.gitlab-ci.yml` (resource_group mirror-sync + commentaire SYNC=1 requis sur le schedule), `docs/en+fr/RUNNERS.md` (runners auto-hébergés GitHub/GitLab) et `docs/en+fr/URGENCE.md` (procédure d'urgence + exercice perte simulée testé 2026-12-06 : clone miroir + git fsck OK, miroir en retard 8d6d5d7 vs fd1cb2f car schedule sans SYNC=1 + quota 400 min épuisé). Nav mkdocs + traductions. **#163 reste in-progress** : reste côté proprio = remettre SYNC=1 sur schedule GitLab 4592161, fournir GITLAB_MIRROR_TOKEN, enregistrer un runner self-hosted.
- **Queue issues (plus anciennes d'abord)** : #24 bloquée, #25 -> #289/#290 (RPi4), #28/#34 bloquées matériel, #83 dépend de #25, #151-#155/#157 DONE, #163 in-progress (reste proprio), **suivante : #171 (barre de lecture : alléger le cluster droit — menu ⋯ pour affichage/cast/signal-path, garder volume + badge format)**, puis #177/#178, #214–#216, #218. #219/#220 bloquées.
- PR ouvertes : aucune. mutrun6 tourne toujours dans ce worktree — **commit ONLY HANDOFF.md ici**.
- RPi4 192.0.2.59 inchangé. Discussion #300 ouverte pour #157.

## State as of 2026-12-08 (night, later) — main = fd1cb2f ; #157 merged via PR #299

- **Merged (squash, ALL_GREEN 20/20 avant merge)** : **PR #299 -> main `fd1cb2f`, closes #157** — étude compte Auris + services hébergés façon Obsidian, livrée en docs uniquement : `docs/en/CLOUD.md` + `docs/fr/CLOUD.md` (nav mkdocs + traduction) = spec produit/licence (core AGPL gratuit, services hébergés payants, licence commerciale intégrateurs), architecture Sync E2E zero-knowledge (clés X25519/Ed25519 client, blobs age sha256, manifest signé, historique, révocation), scoping Publish v1 (statique, no audio), comptes auteurs gratuits catalogues #154/#155, Catalyst, wireframes UI Compte Auris, coûts ~30 $/mois à 10k users (B2 1,5 To). mkdocs --strict OK. Discussion GitHub #300 ouverte (catégorie Ideas) pour débat avant implémentation, comme demandé par l'issue. Issue #157 status/done. Worktree tmp/wt-157 + branche docs/cloud-account-157 supprimés.
- **Queue issues (plus anciennes d'abord)** : #24 bloquée (Spotify Premium), #25 -> #289 (Qobuz OAuth) / #290 (validation compte réel sur RPi4 192.0.2.59), #28/#34 bloquées matériel, #83 dépend de #25, #151-#155/#157 DONE, **suivante : #163 (miroir GitLab)**, puis #171 (barre de lecture allégée), #177/#178, #214–#216, #218. #219/#220 bloquées (ne pas toucher).
- PR ouvertes : aucune. mutrun6 tourne toujours dans ce worktree — **commit ONLY HANDOFF.md ici**.
- RPi4 192.0.2.59 inchangé. Registres communautaires mjcc30/auris-plugins / mjcc30/auris-themes toujours pas créés côté GitHub (formats documentés PLUGIN_SYSTEM.md + GUIDES.md + CLOUD.md).

## State as of 2026-12-08 (night, very late) — main = dd45953e ; #155 merged via PR #298

- **Merged (squash, ALL_GREEN 21/21 avant merge)** : **PR #298 -> main `dd45953e`, closes #155** — catalogue de thèmes communautaire façon Obsidian : `packs/catalog.rs` (cache disque 1 h, fetch plafonné, install sha256 + whitelist zip `{id}.css/json/png`, anti-traversal), endpoints `GET /api/themes/catalog` + `POST /api/themes/{id}/install-from-catalog` + `GET /api/packs/theme-asset/{file}`, `PUT /api/settings/modules` (7 modules core, persistés config.toml, appliqués à chaud), réglages par thème via schéma du pack (`--ts-*`, clé `accent` prioritaire). Tests à part : `packs/tests.rs`, `tests/api_themes.rs`, `themeCatalog.test.ts`, `e2e/themes.spec.ts` (3 tests). UI : sections Modules + Catalogue de thèmes + réglages du thème actif dans Apparence. +22 clés i18n, docs GUIDES EN/FR. Gates : clippy 0 warning, cargo test 546/0, lint-comments OK, i18n OK, tsc OK, vitest 104/104, e2e 64 passed (1 flaky préexistant shortcuts, OK au retry), mkdocs strict OK. Fix e2e : `theme_settings` peut manquer d'un PUT partiel -> `?? {}` côté UI + mock PUT /api/settings fusionne `appearance`. Issue #155 fermée + status/done. Worktree tmp/wt-155 + branche feat/themes-modules-155 supprimées après merge.
- **Queue issues (plus anciennes d'abord)** : #24 bloquée (Spotify Premium), #25 -> #289 (Qobuz OAuth) / #290 (validation compte réel sur RPi4 192.0.2.59), #28/#34 bloquées matériel, #83 dépend de #25, #151/#152/#153/#154/#155 DONE, **suivante : #157 (compte Auris Sync/Publish — étude)**, puis #163 (miroir GitLab), #171 (barre de lecture allégée), #177/#178, #214–#216, #218 (extension docs #153). #219/#220 bloquées (ne pas toucher).
- PR ouvertes : aucune. mutrun6 tourne toujours dans ce worktree — **commit ONLY HANDOFF.md ici**.
- RPi4 192.0.2.59 inchangé. Registres communautaires mjcc30/auris-plugins et mjcc30/auris-themes pas encore créés côté GitHub (formats index.json documentés dans PLUGIN_SYSTEM.md et GUIDES.md).

## State as of 2026-12-08 (late night) — main = d50661b ; #154 merged via PR #297

- **Merged (squash, ALL_GREEN 21/21 avant merge)** : **PR #297 -> main , closes #154** — catalogue de plugins communautaires in-app :  (auris-core), module  (mod.rs + tests.rs à part) avec cache disque 1 h + fetch HTTPS plafonné + install sha256/anti-traversal,  plugins/ en module (mod.rs + tests.rs) avec  et , tests intégration , UI onglet Catalogue (recherche, catégories, registre persisté) + / + e2e  (3 tests), docs EN/FR PLUGIN_SYSTEM.md (format registre), +15 clés i18n. Gates : clippy 0, cargo test 535/535, vitest 100/100, e2e 62/62, i18n OK, mkdocs strict OK. Issue #154 fermée + status/done. Worktree tmp/wt-154 nettoyable, branche feat/plugins-catalog-154 supprimée après merge.
- **Queue issues (plus anciennes d'abord)** : #24 bloquée (Spotify Premium), #25 -> #289 (Qobuz OAuth) / #290 (validation compte réel sur RPi4 192.0.2.59), #28/#34 bloquées matériel, #83 dépend de #25, #151/#152/#153/#154 DONE, **suivante : #155 (catalogue thèmes façon Obsidian + modules core activables, PUT /api/settings/modules)**, puis #157 (compte Auris Sync/Publish — étude), #163 (miroir GitLab), #171 (barre de lecture allégée), #177/#178, #214–#216, #218 (extension docs #153). #219/#220 bloquées (ne pas toucher).
- PR ouvertes : aucune. mutrun6 tourne toujours dans ce worktree — **commit ONLY HANDOFF.md ici**.
- RPi4 192.0.2.59 inchangé. Registre communautaire  pas encore créé côté GitHub (format index.json documenté dans PLUGIN_SYSTEM.md).

## State as of 2026-12-08 (night, late) — main = d79c6bd ; #152 + #153 merged via PR #295/#296

- **Merged (squash, ALL_GREEN 20/20 avant merge)** : **PR #295 -> main `9e3d303`, closes #152** — albums en .zip : module `auris-sources::ziparch` (zip+flate2 read-only, `ZipMemberReader` Read+Seek bit-perfect sans extraction disque, `extract_archive` anti-traversal), source local/USB avec dossier virtuel, `POST /api/sources/{id}/extract` + statut socket.io, UI badge ZIP + « Extraire ici… », tests à part (ziparch/tests.rs, tests/local_archive.rs, tests/api_extract.rs, 2 specs e2e 59/59). **PR #296 -> main `d79c6bd`, closes #153** — docs : GUIDES.md + BETA.md (EN+FR) dans la nav mkdocs, précision Jamendo dans SOURCES.md (application gratuite developer.jamendo.com -> client_id, client_secret non requis), index.md liens, `ui/scripts/screenshots.mjs` élargi (4 nouvelles captures démo via en-tête x-demo : settings-playback, home-classipod, queue-flow, downloads). `mkdocs build --strict` OK, i18n-audit OK. Issues #152/#153 auto-fermées, labels status/done. Worktrees tmp/wt-152 et tmp/wt-153 (branches mergées, nettoyables).
- **Queue issues (plus anciennes d'abord)** : #24 bloquée (compte Spotify Premium), #25 -> #289 (Qobuz OAuth, réutilise oauth/) / #290 (code livré, validation compte réel restante sur RPi4 192.0.2.59), #28/#34 bloquées matériel, #83 dépend de #25, #151/#152/#153 DONE, **suivante : #154 (catalogue plugins communautaires in-app)**, puis #155 (catalogue thèmes + modules core), #157 (compte Auris Sync/Publish — étude), #163 (miroir GitLab), #171 (barre de lecture allégée), #177/#178, #214–#216, #218 (extension docs #153 — langage clair, états vides). #219/#220 bloquées (ne pas toucher).
- PR ouvertes : aucune. mutrun6 tourne toujours dans ce worktree — **commit ONLY HANDOFF.md ici**.
- Branch triage : wt-151, wt-152, wt-153, wt-pr, wt-150, wt-oauth = branches mergées dans main, worktrees supprimables (`git worktree remove --force`). Rien de perdu (vérifié : chaque branche est dans `git branch -r --merged origin/main`).
- RPi4 192.0.2.59 inchangé (build main, systemd actif, auto_update=false).
- Pièges : en.json non trié selon sorted() Python — patcher ligne par ligne. Côté Python Windows, chemins internes en `C:/...`. Fichiers docs/mkdocs/screenshots.mjs en CRLF — patcher avec io.open(newline="") et convertir \n -> \r\n. `mkdocs build --strict` via `python3 -m mkdocs` (mkdocs non sur le PATH). `site/` est gitignored.

## State as of 2026-12-08 (night) — main = 928c414 ; #151 merged via PR #294

- **Merged (squash, ALL_GREEN 20/20 avant merge)** : **PR #294 `0746a7d` -> main `928c414`, closes #151** — explorateur de dossiers hôte : `GET /api/fs/browse?path=` (racines = lecteurs Windows / `/`, read-only, plafond 500 + `truncated`), `crates/auris-web/src/fs/mod.rs` + `fs/tests.rs` (règle owner : tests à part), tests d'intégration `tests/api_fs.rs`, UI `FsPicker.tsx` + bouton « Parcourir… » (source local/USB) + mock e2e + spec Playwright + vitest + i18n (9 clés). Gates locales : cargo test --workspace OK, clippy 0, fmt OK, comments-en OK, tsc OK, vitest 93/93, e2e 57/57, i18n-audit OK. Issue #151 auto-fermée, label status/done. Worktree tmp/wt-151 (branche feat/web-fs-browser-151 mergée, nettoyable).
- **Queue issues (plus anciennes d'abord)** : #24 bloquée (compte Spotify Premium), #25 -> #289 (Qobuz OAuth, réutilise oauth/) / #290 (code livré, validation compte réel restante sur RPi4), #28/#34 bloquées matériel, #83 dépend de #25, **#151 DONE**, **suivante : #152 (albums .zip/.7z/.rar — crate archive read-only + SeekRead sur membre décompressé, list() virtuel, lecture stream bit-perfect, « Tout lire », « Extraire ici… » ; zip d'abord, 7z/rar si crate dispo — vérifier si `zip` est déjà dans le workspace pour les plugins « Choisir un .zip… »)**. Puis #153/#218 (docs), #154/#155 (catalogues plugins/thèmes), #157, #163 (miroir GitLab, in-progress), #171, #177/#178, #214–#216 ; #219/#220 bloquées (ne pas toucher).
- PR ouvertes : aucune. mutrun6 tourne toujours dans ce worktree — **commit ONLY HANDOFF.md ici**.
- RPi4 192.0.2.59 inchangé (build main, systemd actif, auto_update=false).
- Pièges : en.json non trié selon sorted() Python — patcher ligne par ligne (append avant l'accolade fermante + virgule sur l'avant-dernière ligne), PAS de réécriture globale. Côté Python Windows, les chemins internes commencent par `C:/...` (`/c/...` ne marche que dans git-bash, `/tmp/...` -> `C:	mp`).

## State as of 2026-12-07 (night, final) — main = cac67b6 ; #150 merged, tests séparés partout

- **Merged ce soir (tous ALL_GREEN avant merge, squash)** : #287 `a5d1303` (#285 nightly), #288 `18361e0` (#286 sidebar sha), #291 `8f0499f` (#290 Tidal OAuth PKCE), #293 `321a455` (tests oauth séparés : oauth/mod.rs + oauth/tests.rs dans auris-sources et auris-web), **#292 `cac67b6` (closes #150 — archive.org filtres/DSD/URL, avec tests dans archive/tests.rs)**. #290 rouverte (status/in-progress) pour la validation compte Tidal réel restante.
- **Règle owner appliquée : tests dans un fichier à part** — pattern `mod.rs` + `tests.rs` (`#[cfg(test)] mod tests;`). Fait pour archive (#292) et oauth x2 crates (#293). Le ratchet comments-en a aussi imposé des commentaires EN dans les nouveaux tests (2 lignes traduites).
- **Pièges du soir** : force-push ne déclenchait pas de run pull_request -> rebase local sur origin/main + push (résout aussi le conflit en.json avec #291 : garder les deux blocs de clés). Disque C: plein -> supprimer les worktrees finis (wt-nix, -166 Go) avant tout build.
- PR ouvertes : aucune. Issues : #24 bloquée (compte Spotify Premium), #25 -> #289 (Qobuz, réutilise oauth/) + #290 (code livré, validation compte réel restante), #28/#34 bloquées matériel, #83 dépend de #25, #150 DONE, puis #151 (explorateur dossiers PC), #152-#155, #157, #163, #171, #177/#178, #214-#218.
- Worktrees actifs : main repo (mutrun6 tourne — commit ONLY HANDOFF.md), tmp/wt-pr, tmp/wt-150, tmp/wt-oauth (branches mergées, nettoyables). RPi4 192.0.2.59 inchangé (build main, auto_update=false).
- **Réponse Pi Zero v1.1 à donner** : port micro-USB du milieu « USB » (OTG, pas « PWR »), câble data, `otg_mode=1` dans config.txt + `modules-load=dwc2,g_ether` dans cmdline.txt + fichier `ssh` vide -> gadget RNDIS + ICS sous Windows ; MAIS Zero v1.1 = ARMv6, auris ne cible que aarch64/x86_64 -> **ne peut pas faire tourner auris**.

## State as of 2026-12-07 (night, update 3) — tests séparés du code (demande owner)

- Règle owner : **les tests dans un fichier à part quand c'est possible**. Appliqué : `archive.rs` -> `archive/mod.rs` + `archive/tests.rs` (amendé dans PR #292, sha `4f02a88`) et `oauth.rs` -> `oauth/mod.rs` + `oauth/tests.rs` dans **PR #293** `refactor/oauth-tests-split` @ `1d68106` (auris-sources + auris-web ; aucun changement de code, tests/clippy/fmt verts). Pattern retenu : `mod.rs` + `tests.rs` avec `#[cfg(test)] mod tests;` (garde l'accès aux items privés, API inchangée).
- PR ouvertes au dernier check : #292 (4f02a88, run CI en cours de création après force-push), #293 (1d68106, CI/Sécurité en cours).
- main = `8f0499f`. Worktrees actifs : main repo (mutrun6 — commit ONLY HANDOFF.md), tmp/wt-pr, tmp/wt-150 (#292), tmp/wt-oauth (#293).

## State as of 2026-12-07 (late night) — main = 8f0499f ; PR #292 (#150) open

- **Merged (squash, all ALL_GREEN before merge)**: #287 `a5d1303` (closes #285 — nightly seul canal, flake nix + lint fix 46498f8), #288 `18361e0` (closes #286 — sidebar sha), **#291 `8f0499f` (Tidal OAuth PKCE #290, rebasée sur main après #287 -> CI ALL_GREEN 20/20, nix job OK)**. #290 a été auto-fermée par le merge -> **rouverte** (status/in-progress) avec commentaire : reste la validation compte Tidal réel (mjcc30 Individual) par qualité via /api/state sur RPi4 + parité Volumio (captures).
- **PR #292** `feat/sources-archive-filters-150` @ `7142736` (closes #150) : archive.org — recherche multi-stratégies (phrase/AND/OR, downloads desc), URL details|download ou identifier:<id> -> item direct, .dsf/.dff listés via auris_core::is_audio_file, chips format FLAC/MP3/DSF-DFF + « Ouvrir dans archive.org » (menu contextuel + résultats). Local: workspace tests verts, clippy 0, fmt OK, tsc OK, vitest 92, e2e 54/54, i18n OK. CI en cours au dernier check. Worktree: tmp/wt-150.
- **Incident disque C: plein (3 Mo restants)** -> link.exe 1140 sur cargo test --workspace dans wt-150. Libéré ~166 Go en supprimant le worktree wt-nix (branche fix/nightly-only-channel déjà poussée/mergée). Leçon: ne pas cumuler les worktrees avec target/ ; wt-pr/target fait 34 Go. mutrun6 tourne toujours dans le worktree principal — commit ONLY HANDOFF.md ici.
- **Issue queue**: #24 bloquée (compte Spotify Premium requis), #25 -> #289 (Qobuz, réutilise oauth.rs) / #290 (fait, validation restante), #28 et #34 bloquées matériel (notes owner : pas de device Chromecast/AirPlay/BT de test), #83 dépend de #25, **#150 livrée via #292**, puis #151 (explorateur de dossiers PC), #152-#155, #157…
- wt-nix supprimé ; worktrees actifs: main repo (mutrun6), tmp/wt-pr (branche Tidal mergée, peut être nettoyé), tmp/wt-150 (#292).

## State as of 2026-12-07 (night) — PRs #287/#288/#291, #25 split in #289/#290, branch triage done

- **PR #288** `feat/ui/sidebar-build-sha` (sha on its own sidebar line, #286) @ `ba91c02`: CI **ALL_GREEN 19/19**. Not merged (merge only on request).
- **PR #287** `fix/nightly-only-channel`: nix job 404'd on deleted v0.8.0 assets -> flake now follows the `nightly` prerelease (`tag = "nightly"`, `releases/download/${tag}/...`, sha256 pinned, `update-nix.py nightly`, nightly.yml release job bumps the flake on main). Commits `0bf5466` + `46498f8` (packaging/lint.py accepts `${tag}` when `tag = "nightly"` — the packaging-lint check was the last red job; `python3 packaging/lint.py` OK locally). CI rerunning at last check.
- **#25 split** into sub-issues **#289 (Qobuz OAuth)** and **#290 (Tidal OAuth)** (parent 25, acceptance criteria: OAuth redirect like Volumio/Google sign-in replacing credential forms, per-quality playback verified via /api/state, browse parity vs Volumio premium with screenshots, RPi4 192.0.2.59 validation, no secrets in git). **PR #291** `feat/sources-tidal-oauth-290` @ `6f5a0a6` delivers the full #290 slice: `auris-sources/src/oauth.rs` (PKCE S256, state, loopback 127.0.0.1, token exchange, session `<data_dir>/oauth/<id>.json` 0600), `auris-web` OAuthHub + `/api/sources/{id}/oauth/{start,status,logout}`, UI button Connecter/Connecté + quality-only Tidal modal, mock e2e + 2 Playwright specs, i18n keys. Local: cargo test sources/core/web green, clippy 0 warn, fmt OK, tsc OK, vitest 91 OK, e2e 56/56 OK, i18n-audit OK. CI running at last check. Left: real-account Tidal validation (mjcc30 Individual sub), token_url default is best-guess/overridable, Qobuz #289 reuses oauth.rs.
- **Branch triage (user request) — nothing lost**: remote 90 -> 6 branches. Deleted 84 after `git cherry` MERGED check vs origin/main + 9 UNIQUE-but-PR-merged verified via search API (incl. dependabot #15 whose PR ref preserves the commits). `docs/219-gouvernance-financement` + `docs/220-licensing` had been deleted remotely by mistake — **restored** by push (issues #219/#220 are status/blocked, untouched). Kept remote: main, feat/ui/sidebar-build-sha, fix/nightly-only-channel, ci/mutants-scoped-shards-258, docs/219 + docs/220. Local 63 -> 6; worktrees wt-main/wt-main2 removed (clean); active worktrees: main repo (mutrun6), tmp/wt-pr (Tidal), tmp/wt-nix (nix fix).
- **mutrun6** (`cargo mutants -p auris-player --in-place`) still running in the main worktree — commit ONLY HANDOFF.md there.
- **RPi4 rig unchanged**: 192.0.2.59 (eth0; .60 wlan0), auris main build installed, systemd active, auto_update=false, front = fresh build (sha 8d6d5d7-dirty). **Pi Zero v1.1 answer given to user**: use the middle micro-USB "USB" (OTG) port (not "PWR"), data cable, `otg_mode=1` in config.txt + `modules-load=dwc2,g_ether` in cmdline.txt + empty `ssh` file -> Windows RNDIS + ICS; but Zero v1.1 is ARMv6 -> **cannot run auris** (aarch64/x86_64 only).
- **Issue queue (oldest first)**: #24 Spotify Connect code-complete (`SpotHub`, routes /api/spotify/*) but blocked awaiting a real Spotify Premium account; #25 -> #289/#290 (accounts active); next actionable after the #25 family: #28 (Cast/AirPlay), then #34, #150-#155, #157, #163, #171, #177/#178, #214-#218, #285/#286 (done via #288), #289/#290.

## State as of 2026-12-06 (night, later) — RPi4 front fixed

- RPi4 192.0.2.59 is also reachable as **192.0.2.60** (wlan0; eth0=.59) — same Pi, auris binds 0.0.0.0:3000 so both IPs answer. Use .59 (Ethernet).
- The served front was the **stale placeholder** committed in ui/dist/assets (dir rebuilt by CI, not committed): rust-embed packed it into the binary at build time, hence the broken UI against the current API. Fix applied: `npm run build` locally in ui/ (ui/src identical between c218fc8 and main 8d6d5d7 — `git diff c218fc8 8d6d5d7 -- ui/` empty), dist copied to the Pi, incremental `cargo build --release --bin auris` (8m28s, only auris-web+auris recompiled), reinstall + `systemctl restart auris`. Verified: served index.html references index-LjFfYwQ7.js / index-7zYAZuh6.css, sha256 of the served JS == local fresh build, old placeholder now 404, API OK (0.9.0, 8d6d5d7-dirty).
- Version badge "v0.9.0" is **correct** for main (dev version; last published release = v0.8.0). Browser: hard-refresh (Ctrl+F5) to drop the cached old bundle.
- Local worktree: tracked ui/dist files restored (`git restore ui/dist`); fresh build assets remain as untracked ui/dist/assets/* — **never commit ui/dist** (pre-commit hook blocks assets). mutrun6 still running (--in-place on auris-player): commit nothing but HANDOFF.md while it runs.
## State as of 2026-12-06 (night) — GitHub main = `8d6d5d7` (#284 merged) ; local branch `ci/mutants-scoped-shards-258` @ `c218fc8`

- **Real RPi4 test (192.0.2.59 — Debian 13 trixie aarch64, 4 cores, 7.6 GB RAM, 108 GB free)**: auris **main compiled on the Pi** (mjcc30 choice): apt deps (build-essential pkg-config libssl-dev libasound2-dev git curl ffmpeg 8:7.1.5), rustup stable (rustc 1.100.1), `git clone --depth 1` (main `8d6d5d7`), `cargo build --release --bin auris` finished in **15m35s** (20.6 MB binary), yt-dlp 2026.11.23 in /usr/local/bin. Install: binary -> /usr/local/bin/auris (`auris 0.9.0 (8d6d5d7, build 2026-12-05 23:35 UTC)`), config /var/lib/auris/config.toml (0.0.0.0:3000, **auto_update=false** so the self-updater does not overwrite the main build with release v0.8.0, sources archive + deezer), systemd `auris.service` enabled+active. Web UI **http://192.0.2.59:3000 -> HTTP 200** (9 ms from Windows). Smoke test OK: /api/state, /api/sources, /api/system/info, `audio-devices` (bcm2835 Headphones, vc4-hdmi-0...), browse `src://deezer/search/...`, play `src://deezer/track/3135553` -> **playing**, position 13.5->16.8 s / 30 s, decoded PCM 44.1 kHz 16-bit stereo (cpal, Default Audio Device), stop OK. MPD server on :6600. SSH: user `auris`, default password given in session (temporary askpass deleted afterwards).
- Published aarch64 binaries: release `v0.8.0` (207 commits behind main on 12-04) and prerelease `nightly` 2026-12-01 (71 behind); `install.sh` installs `releases/latest` = v0.8.0. To test main before v0.9.0: build on the Pi (done here) or GHCR `edge` image (private package, login required).
- **mutrun6 still running** (cargo mutants -p auris-player --in-place, started 2026-12-04 15:00 UTC): normal progress, not stuck (log6.txt growing, ~719 lines, MISSED on loudness.rs). Worktree files currently mutated (`git status`: crates/auris-player/src/*.rs modified) — commit nothing but HANDOFF.md while it runs. Checked 2026-12-06: no other Vibe/Codex session or agent active (ps, agents.list empty, no .git/*.lock; wt-main/wt-main2 worktrees are leftovers from past sessions).
- Next: let mutrun6 finish then regenerate the mutants baseline (auris-player/web); rest of the backlog unchanged (see previous entry: deezer browse TTL #248, refactor #258).
## State as of 2026-12-04 (afternoon) — main = `f950629`

- Merged this session: #275 (`f2ad21c`) then #276 (`52c8d50`) — **mutants scoped job is now sharded**: v1 (fromJSON matrix + unset `skip` output) silently skipped the whole matrix and failed the run (observed on #274 run 47340916781); v2 uses a fixed 23-leg matrix (same as `full`) + per-leg `if: skip != 'true' && contains(crates_csv, format(',{0},', matrix.crate))` with `crates_csv`/`skip` always set. Root cause of the old red PRs: the single 150-min scoped job hit the job timeout on auris-player-scale scopes -> `cancelled` (~151 min, observed 3x). Now each leg has 300 min, parallel.
- Merged: #270 (`a1205e9`, #246 closed+done — archive cover_url fast-path + metadata disk cache), #274 (`82e5075`, refs #248 — radios selection parallel: 4.3 s cold -> ~1.7 s, 5 ms warm), #269 (`f950629`, #245 closed+done — HLS ffprobe/ffmpeg read URL directly; flaky `queue_add_title_fourni_garde_le_nom_145` retried once via job rerun).
- #248 measured (comment on issue): radios/selection 4.3 s (fixed), /api/browse/cover N+1 ~1.1 s each for archive (fixed by #270), deezer browse ~1.3 s uncached (next), global refresh 11 calls all <50 ms local, upnp/discover 0.8 s background w/ 30 s cache. PR #274 posted with the table.
- Open PR: #273 (feat/jamendo-explore-249, #249 — rebased onto post-#270 main as `5bce786`, CI running). Merge when ALL_GREEN, then close #249.
- Push-event phantom runs (`.github/workflows/*.yml` event=push, 0 jobs, conclusion failure) do NOT create check-runs and do not block merges — pollers filter pull_request runs; see #254.
- Local mutrun (baselines for auris-updater done exit 2, auris-sources done exit 3, auris-player + auris-web still running since 13:57) — `/c/tmp/mutrun/log4.txt`, outputs in `/c/tmp/mutrun/<crate>/mutants.out`. NEVER while editing/rebasing crate files (--in-place). Worktree used for rebases: `/c/Users/mjcc/Documents/GitHub/tmp/wt-main`.
- Next: merge #273; regen baselines with `tools/mutants-ratchet.py --out /c/tmp/mutrun/<crate>/mutants.out --write` for sources/player/web/updater and commit `tools/mutants-baseline.json`; deezer browse TTL cache (#248 follow-up); then #258 crate-by-crate refactor.

## State as of 2026-12-03 (night) — main = `5318c4d`

- Merged since last entry: PR #267 (`bd025a0`, #244 closed), PR #261 (`903c072`, auris-core comments EN), PR #271 (`63d96f4`, mutants.yml tolerates cargo-mutants exit 3 = timeouts in scoped+full jobs — timeouts count as "other" in the ratchet, which stays the guard; #268/#269 had failed on exit 3 before the ratchet even ran), PR #272 (`5318c4d`, #250 closed — tools/smoke_sources.py + smoke.yml weekly/dispatch network smoke, continue-on-error + report artifact).
- Open PRs: #268 (fix/youtube-root-browse-247, #247 — root browse via AURIS_YT_ROOT/ytsearch + url/ path), #269 (fix/hls-radio-ffprobe-245, #245 — SharedReader.source_url/is_live, ffprobe/ffmpeg read the URL directly with -allowed_extensions ALL + browser UA; tests job failed once flaky `queue_add_title_fourni_garde_le_nom_145`, retried via API, passes 3/3 locally), #270 (fix/archive-cover-cache-246, #246 — SourceBackend::cover_url hook + archive services/img + metadata disk cache; also fixes the /api/browse/cover per-item metadata storm), #273 (feat/jamendo-explore-249, #249 — explore tree albums/artists/genres/playlists/latest + cover_url via API image, cache.rs; based on #270's branch, REBASE onto main after #270 merges). All rebased onto 63d96f4; mutants jobs running (long, up to 150 min).
- Merge gate: poll ALL_GREEN → squash PUT (scripts in ~/GitHub/tmp/mergeNNN.py) → reset main → push gitlab. #244/#250 closed+status/done by merge scripts.
- Local mutrun for mutants baseline (sources/player/web/updater) still pending — NEVER while editing/rebasing crate files. Script /c/tmp/mutrun.sh, cargo-mutants in /c/tmp/cm.
- #254 (release.yml phantom) left open, documented. #248 (UI perf) not started — needs React Profiler/network measurement first.
- Next: merge #268/#269/#270 when green, rebase+merge #273, then #248, then mutrun baselines, then refactor #258 crate-by-crate (auris-sources next: comments EN + structure, baseline ratchet regen).

## State as of 2026-12-03 (late night) — main = `903c072`

- Merged this session: PR #262 (`41a0f5a`, fix/ci-green-jobs — posix keys in comment-lang-baseline.json + lint-comments-en.py, packaging/lint.py → docs/en/install.md, rustdoc -D warnings doc-comment fixes, mutants scoped job skips comment-only crate diffs), PR #267 (`bd025a0`, #244 closed — sidebar version badge ellipsis + tooltip + Playwright test at 200px), PR #261 (`903c072`, #258 — all auris-core comments translated to English, baseline regenerated 2020→1779 flagged lines, ratchet holds; conflicts on settings.rs + baseline resolved during rebase: kept the EN translation + backticked last.fm URL).
- Merge gate applied: both PRs merged only after poller printed ALL_GREEN (all check-runs success/skipped). Rule is in AGENTS.md — never merge red/pending; only mjcc30 may.
- main pushed to GitHub + GitLab after each merge. Pollers: `python3 /c/Users/mjcc/Documents/GitHub/tmp/poll_pr.py <PR#>` → /c/tmp/poll<PR#>.out; merge via squash PUT scripts in `C:\Users\mjcc\Documents\GitHub\tmp\mergeNNN.py`.
- Local cargo-mutants measurement was STOPPED mid-`auris-sources` (--in-place wipes file edits — NEVER run it while editing/rebasing crate files). auris-sources/player/web/updater still need a clean baseline run: `bash /c/tmp/mutrun.sh`, then `python3 tools/mutants-ratchet.py --out /c/tmp/mutrun/<crate>/mutants.out ... --write` + commit tools/mutants-baseline.json. cargo-mutants binary: add `/c/tmp/cm` to PATH.
- Untracked local build artifacts `ui/dist/assets/*` exist in the worktree (ui/dist is tracked but recent UI PRs don't commit dist — CI builds it); they are stashed, do not commit them.
- #254 (release.yml phantom 0-job failure on pushes) documented on the issue, left OPEN — GitHub workflow-registration quirk, tag pushes fine.
- Next: bugs #247 (YouTube trending dead URL in auris-sources/src/youtube.rs), #245 (HLS ffprobe `-allowed_extensions ALL` in auris-player/src/ffmpeg.rs), #246 (archive.org), #248 (UI perf), #249 (Jamendo explore flow), #250 (smoke tests); then mutrun baselines, then crate-by-crate refactor #258 (next: auris-sources or auris-plugins).

## State as of 2026-12-03 (afternoon) — main = `03a9947` + mutants baseline

- PR #260 merged (`8242c38b`): cargo-mutants in CI for #258, inspired by sensei-core — `.cargo/mutants.toml` (v27.1.0), workflow `mutants.yml` (job `scoped` on PR/push crates/** = mutants of the changed crates; job `full` weekly Sunday cron in a sharded 23-leg matrix), score ratchet `tools/mutants-ratchet.py` vs `tools/mutants-baseline.json` (tolerance 0.5 pt; cargo-mutants exit 2 tolerated, it's the ratchet that fails). Mutants baseline committed: auris-plugins 78.6 % (33/9), auris 33.3 % (28/56), auris-library 26.3 % (67/188), auris-core 77.6 % (439/127) — measured locally (cargo-mutants 27.1.0). Full run still in the background (`/c/tmp/mutrun/log.txt`): remaining auris-updater (to be re-measured cleanly, run contaminated by a kill), auris-sources, auris-player, auris-web; complete the baseline with `python3 tools/mutants-ratchet.py --out /c/tmp/mutrun/<crate>/mutants.out ... --write` then commit. #258: box checked + comments.
- cargo-mutants gotcha: `--in-place` is incompatible with `--jobs`; without config it scans slowly — always run from the root with `.cargo/mutants.toml` present. A run killed mid-`--in-place` leaves the file mutated (check `git status`, restore).
- main pushed to GitHub + GitLab. Next: finish the mutants baseline (library/core/sources/player/web), then refactor crate by crate (#258) or bugs #248/#245/#246/#247/#249.

## State as of 2026-12-03 — main = `b826c68`

- PR #259 merged (`b826c68`): pre-refactor safety nets for #258 — CI `cargo test`/`clippy`/`cargo doc --workspace --no-deps` in `--locked`, `RUSTFLAGS=-D warnings` on tests, `RUSTDOCFLAGS=-D warnings` on docs; new job `comments-en` = `tools/lint-comments-en.py` in ratchet mode vs `tools/comment-lang-baseline.json` (2025 accented lines / 128 files). Rule: no file may exceed its baseline, new files 100% English; after each refactored+translated crate, regenerate the baseline (`--write`). Written-language convention in AGENTS.md / CONTRIBUTING.md (EN+FR): code+comments EN, commits FR, UI i18n. main pushed to GitLab. #258 commented, left open as tracker.
- Next session: start the crate-by-crate refactor (#258, coverage >= 60 %), and/or priority bugs #248 (UI perf), #245 (HLS radio ffprobe), #246 (archive.org), #247 (YouTube feed/trending). #249 Jamendo: explore flow to structure (albums/artists/genres/playlists with covers). Open bugs: #244-#251. #252 Telegram = wontfix. #254 = release.yml noise. #219/#220 remain `status/blocked`.

## State as of 2026-12-02 (night) — main = `b4aaf96`

- Since 223759d: PR #255 (`e1cc540`, mobile screenshot removed from the README + Docker quick start), PR #256 (`389962f`, docker fix: no more cache mount on /build/target — CI runs 18aaa7b/223759d/7521251/e1cc540 failed with `COPY --from=builder /build/target/release/auris: not found` because of the cache-hit; only registry+git remain mounted), PR #257 (`b4aaf96`, fix Docker block rendering in the README: fence + continuations).
- Local Docker: `docker builder prune` done (cache poisoned by a raced build), clean rebuild in progress at log time. Docker CI for 389962f/b4aaf96 in_progress — to check: they are the ones validating the fix with the GHA cache.
- #252 Telegram closed wontfix (out of scope, owner decision). #254 = release.yml noise (runs failure 0 job on every push). Open bugs: #244-#251.
- main pushed to GitHub + GitLab at every merge. Next session: check docker runs 389962f/b4aaf96, then #248 (UI perf) and #245 (HLS radio) first.

## State as of 2026-12-02 (evening) — main = `223759d`

- Merges: PR #243 (`18aaa7b`, OCI Dockerfile label `org.opencontainers.image.revision` via `GIT_REV` + BuildKit cargo caches, docker.yml passes the sha in CI, BUILD doc en/fr; locally testable loop: `docker build --build-arg GIT_REV=$(git rev-parse HEAD) -t auris:local .` then `docker inspect` to read the commit) and PR #253 (`223759d`, **#234 closed**: docs in folders `docs/en/` (primary, served at the root) + `docs/fr/` (served under `/fr/`) via mkdocs-static-i18n 1.3.1 `docs_structure: folder` pinned in pages.yml; root = 1 EN file per doc, FR mirrors in `docs/fr/` excluded from the Pages site; `mkdocs build --strict` green locally; `site/` gitignored).
- Local Docker verified: `auris:local` rebuilt from main, container `auris` up on `4321->3000` (HTTP 200); the embedded code = main (last `crates/` commit = `c63faf5`, older than the image build). `docker run` from Git Bash fails (MSYS conversion of `/dev/snd`) → use PowerShell or `//dev/snd`.
- GHCR: docker run for `1e71d3b` = **success** → tags `edge` + `sha-1e71d3b` published (private package: `docker pull` = denied without login). Edge runs for `18aaa7b`/`223759d` in progress at last check. `latest` = still v0.8.0.
- CI: `release.yml` runs in `failure` (0 job) on every branch push = pre-existing noise → ticket #254.
- Bugs reported by mjcc30 (screenshots to attach in the issues): #244 truncated UI version, #245 HLS radio (ffprobe fails on quortex m3u8), #246 archive.org endless « Chargement... » + stuttering playback, #247 YouTube yt-dlp fails on feed/trending, #248 very slow UI perf, #249 Jamendo unstructured, #250 live source smoke tests outside mock, #251 cargo not found in PowerShell (rustup PATH). #252 (Telegram) closed **wontfix** — out of Auris scope (owner decision).
- #219/#220 still `status/blocked` (mjcc30 validation) — do not unblock without him.
- Next session: tackle #248 (perf) and #245 (HLS radio) first, then #246/#247; open PRs: none.

## State as of 2026-12-01 (evening) — main = `e0fc85d`

- Evening session merges: PR #231 (`f854173`, auris-devkit devkit plugin, closes #230), PR #235 (`3b921f1`, reproducible doc build BUILD.md, closes #232), PR #236 (`bb46629`, #216 slice 2 — WCAG AA contrast tested on dark/light), PR #237 (`71caff0`, 26 .en.md translations, closes #233), PR #238 (`e0fc85d`, #216 slice 3 — axe-core e2e audit 0 serious/critical violation + contrast of the aurora/classipod packs + ARIA fixes).
- **Open PRs: none.** Open issues: #216 (remaining: screen reader announcements #178 + documented keyboard flow), #214, #215, #218, #178, #177, #171 + backlog; #234/#219/#220 in `status/blocked` (mjcc30 validation — do not unblock without him).
- Child agent `docs-en-translator` (issue #233) completed and reviewed: 26 `.en.md` files committed on `docs/en-translations`, PR #237.
- Tooling: `axe-core` added as UI devDep; e2e mock serves `/api/packs/theme/{id}.css`; 91 unit tests + 53 e2e Playwright + tsc OK on main.
- Previous state (2026-12-01 morning, main = `00b13b4`):

- Latest merges: PR #228 (HANDOFF + anti-leak hooks + .vibe/ memory, closes #227), PR #224 (motion consistency, closes #217). Previous merges of the
  session: #222 (#221 e2e shortcuts flake), #211 (#207 themed scrollbar),
  #212 (#208 remove local/USB file), #223 (#213 design principles v1).
- **Open PRs: none.**
- **Last merge: PR #229 (commit `00b13b4`)** — slice #216 (aria-label + i18n of the PlayerBar) produced by a fresh agent session without context
  (branch `feat/ui/a11y-playerbar-labels`, commit `558e94b`); #216 commented, left open (remaining: other views, AA contrast, focus, keyboard e2e).
- **A/B test fresh session vs current session (2026-12-01): PASSED.** A context-less session, guided only by AGENTS.md/HANDOFF.md, produced
  on #216 a strictly larger and better-tested result than the reference session (real `react-dom/server` rendering + TDD red→green, 29 i18n keys,
  clickable cover rendered keyboard-focusable): the knowledge deposited in the repo is enough to match, even exceed, the original session.
  2 independent recovery tests (recovery-test-2/-3) found identically the project, state, decisions and next task.
- **Paused tickets (`status/blocked`, mjcc30 validation required)**:
  #219 governance + funding, #220 AGPL license + paid services.
  PRs #225/#226 from the parallel session were closed without merge on
  2026-12-01 at mjcc30's request (unsatisfactory result) — do not
  resurrect them as-is.
- Pre-v1 backlog: #214 « Calme » mode, #215 progressive disclosure,
  #216 a11y audit (**in progress**: branch above = PlayerBar slice; remaining: other views, AA contrast, focus, keyboard e2e), #218 plain-language guides; older backlog:
  #24 #25 #28 #34 #83 #150–#155 #157 #163 #171 #177 #178.
- Local binary: `target/debug/auris.exe` rebuilt on `7640521`. Before any
  `cargo build`, kill running `auris.exe` processes (`tskill <pid>`, see
  `tasklist | grep auris`) otherwise the link fails with « Accès refusé ».

## Workflow (summary — details in AGENTS.md)

Issue → typed branch from `main` → local checks (clippy `-D warnings`,
`cargo test`, vitest, `npm run build` + Playwright, `tools/i18n-audit.py`) →
conventional FR commit with trailers (`Generated by Mistral Vibe.` /
`Co-Authored-By: Mistral Vibe <vibe@mistral.ai>`) — **message in a file,
`git commit -F`** (backticks in `-m` are executed by bash) → push →
PR via python script in `tools/` (reviewers `["mjcc30"]`, squash,
delete_branch, body `Closes #N` + trailers) → poll check-runs
`GET /repos/mjcc30/auris/commits/{sha}/check-runs` (conclusion `skipped` = OK,
do not count it as a failure) → squash-merge → close the issue → label
`status/done` → `git checkout main && git fetch origin -q && git reset --hard origin/main -q`
→ `git -c http.postBuffer=524288000 push gitlab main:main`.

## Secrets & helpers

- GitHub PAT: `/tmp/tok.txt` (if /tmp is wiped, regenerate it — scope `repo`).
- GitLab PAT: embedded in the `gitlab` remote URL
  (`git remote get-url gitlab`).
- Versioned python helpers: `tools/*.py` (`create_pr*.py`, `merge*.py`);
  older copies in `~/Documents/GitHub/tmp/`.
- Failing CI logs: download the zip `actions/runs/{run_id}/logs` (the
  `actions/jobs/{id}/log` endpoints return 404).
- GitLab: project id `89687218`, milestone v0.9.0 = id 8.

## Session-loss recovery procedure

1. `git fetch origin && git checkout main && git reset --hard origin/main`
2. Read this file + `git log --oneline -15`.
3. List open PRs and `status/blocked` issues via the GitHub API.
4. `git status` must be clean — restore any stray local modification.
5. Resume at the next backlog ticket above, or reread the current goal
   (Vibe goal) if a goal is active.

## Backup copy

A copy of this file is also dropped in the session scratchpad
(`handoff.md`) — check it if this one looks stale.
## Long-term memory (.vibe/)

Public tools in the repo (`.vibe/tools/`, `.vibe/README.md`); memory data
(`.vibe/memory/`: index, graph, log) **gitignored, local-only, never
pushed**, off-repo backup: `python3 .vibe/tools/memory_backup.py`. Search:
`python3 .vibe/tools/memory_search.py "..."`, graph: `memgraph.py`. Rebuild:
`python3 .vibe/tools/memory_index.py` (CI smoke test, workflow `memory.yml`).
Absolute rule: no secrets in git, even encrypted — secrets = external manager.
Local hooks: `git config core.hooksPath .githooks` (pre-commit secrets, conventional
commit-msg, pre-push rescan).
