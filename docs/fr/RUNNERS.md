# Runners auto-hébergés (GitHub Actions + CI GitLab) — #163

Les runners GitHub hébergés ont un quota mensuel de minutes et les runners
partagés GitLab.com sont plafonnés à 400 min/mois en gratuit (les pipelines
planifiés du miroir échouent déjà avec `ci_quota_exceeded` quand il est
épuisé). Dans ce cas, les jobs lourds (e2e Playwright, builds nix, fuzz)
basculent sur des **runners auto-hébergés** — des machines à soi, coût 0.

## 1. Runner GitHub Actions (machine Windows)

La machine Windows de dev peut faire tourner un runner en service :

```powershell
# 1. Télécharger actions-runner depuis https://github.com/actions/runner/releases
# 2. Configurer (éphémère recommandé sur un dépôt public : le runner est
#    détruit après chaque job et jamais réutilisé)
./config.cmd --url https://github.com/mjcc30/auris --token <JETON_ENREGISTREMENT> --ephemeral --labels self-hosted,windows
# 3. Installer en service (compte dédié à faibles droits)
./svc install ; ./svc start
```

- Jeton d'enregistrement : dépôt → Settings → Actions → Runners → New runner.
- **Avertissement dépôt public** : un runner auto-hébergé sur un dépôt public
  peut être abusé pour exécuter du code arbitraire depuis des PR de forks.
  Mitigations : runners éphémères (`--ephemeral`), compte dédié non privilégié,
  aucun secret dans l'environnement du runner, et les PR de forks restent sur
  `runs-on: ubuntu-latest`.
- Routage des jobs lourds : `runs-on: [self-hosted, windows]` dans le job
  (ex. futur job `e2e-windows` ou `fuzz`). La CI par défaut reste sur les
  runners hébergés par GitHub.

## 1b. Pool de runners Linux `auris-pc` (WSL sur le PC de dev)

Le PC de dev (Ryzen 8 cœurs, 94 Go RAM) fait tourner 4 agents Linux dans sa
distro Debian WSL, enregistrés avec les labels `self-hosted, linux, x64,
auris-pc`. Les jobs cargo lourds — actuellement les shards `cargo-mutants`
de `mutants.yml` — utilisent `runs-on: [self-hosted, linux, x64, auris-pc]` :
0 minute GitHub, pas de file d'attente, et `rust-cache` + `CARGO_INCREMENTAL=1`
persistent entre les jobs sur la même machine.

```bash
# setup one-time (services systemd dans WSL, survivent aux redémarrages)
GITHUB_TOKEN=ghp_... ./tools/selfhosted-runner-setup.sh   # 4 agents par défaut
systemctl status auris-runner@1
```

- Les PR fork n'atterrissent jamais ici : le job mutants a
  `if: github.event.pull_request.head.repo.fork == false` — elles restent
  sur `ubuntu-latest`.
- Un mutant en boucle infinie ne peut pas OOM la machine hôte : le step pose
  `ulimit -d 6291456` (6 Go).
- Les runners auto-hébergés vivent sous `/mnt/d/projects/auris/runners`
  (`D:\projects\auris`, hors `C:`). Les `TMPDIR` et `CARGO_TARGET_DIR` par leg
  restent sur l'ext4 natif de WSL (`$HOME/auris-mutants-tmp/run-<id>-<crate>-<shard>`)
  car 9p/DrvFs (`/mnt/d`) fait planter `rustc` en `SIGSEGV` au chargement des
  proc-macros `.so`.
- Chaque leg de `mutants.yml` supprime immédiatement son dossier build/tmp dans
  une étape `if: always()` après l'upload de `mutants.out` ; le timer systemd
  (`auris-mutants-purge.timer`, installé par `tools/selfhosted-runner-setup.sh`)
  sert de filet de sécurité toutes les 15 min pour les legs annulés (> 3 h,
  uniquement quand aucun leg ne tourne).
- Pour retirer le pool : `systemctl disable --now auris-runner@1..4`, supprimer
  les runners dans repo → Settings → Actions → Runners, et remettre
  `runs-on: ubuntu-latest`.

## 2. Runner GitLab (pour le projet miroir)

Enregistrer un runner sur `gitlab.com/maxime.cordeiro1/auris` (Projet →
Settings → CI/CD → Runners → New project runner) :

```bash
# VM Linux ou la machine Windows (executor shell)
gitlab-runner register --url https://gitlab.com --registration-token <JETON> \
  --executor shell --tag-list self-hosted,linux --description "backup-runner"
gitlab-runner install ; gitlab-runner start
```

Puis décommenter `tags: [self-hosted, linux]` sur les jobs lourds du
`.gitlab-ci.yml` (ou sur `sync-from-github`) pour qu'ils n'attendent plus le
quota des runners partagés. Le job `sync-from-github` est prioritaire : c'est
lui qui maintient le miroir à jour même quand le quota est épuisé.

## 3. Quand basculer

| Symptôme | Action |
|---|---|
| Minutes GitHub Actions qui fondent | passer `e2e`/`fuzz`/nix sur `[self-hosted, windows]` |
| Pipelines planifiés GitLab en `ci_quota_exceeded` | taguer `sync-from-github` + jobs lourds avec le runner auto-hébergé |
| Machine runner hors ligne | les jobs retombent sur les runners hébergés (ou échouent visiblement — le miroir ne doit jamais être sauté silencieusement) |

## 4. Socle sécurité

- Comptes runner : pas de droits admin, pas d'accès au gestionnaire de mots de passe.
- Les jetons vivent dans le compte de service du runner / la config gitlab-runner, jamais dans le dépôt (le secret GitHub `GITLAB_MIRROR_TOKEN` n'est lisible que par le workflow `mirror.yml`).
- Runners éphémères autant que possible ; renouveler les jetons après une fuite.
