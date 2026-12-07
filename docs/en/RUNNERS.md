# Self-hosted runners (GitHub Actions + GitLab CI) — #163

GitHub-hosted runners have a monthly minutes quota and GitLab.com shared
runners are capped at 400 min/month on the free tier (the mirror's scheduled
pipelines already fail with `ci_quota_exceeded` when it is exhausted). When
that happens, heavy jobs (e2e Playwright, nix builds, fuzz) move to
**self-hosted runners** — machines you control, cost 0.

## 1. GitHub Actions runner (Windows machine)

The dev Windows box can run a runner as a service:

```powershell
# 1. Download actions-runner from https://github.com/actions/runner/releases
# 2. Configure (ephemeral recommended on a public repo: the runner is
#    destroyed after each job and never reused)
./config.cmd --url https://github.com/mjcc30/auris --token <REGISTRATION_TOKEN> --ephemeral --labels self-hosted,windows
# 3. Install as a service (run as a dedicated low-privilege account)
./svc install ; ./svc start
```

- Get the registration token: repo → Settings → Actions → Runners → New runner.
- **Public repo warning**: a self-hosted runner on a public repository can be
  abused to run arbitrary code from fork PRs. Mitigations: ephemeral runners
  (`--ephemeral`), a dedicated unprivileged account, no secrets in the
  runner's environment, and fork PRs keep `runs-on: ubuntu-latest`.
- Routing heavy jobs: `runs-on: [self-hosted, windows]` in the job (e.g. a
  future `e2e-windows` or `fuzz` job). Default CI stays on GitHub-hosted
  runners.

## 1b. Linux runner pool `auris-pc` (WSL on the dev box)

The dev PC (Ryzen 8-core, 94 GB RAM) runs a pool of 4 Linux agents inside its
Debian WSL distro, registered with labels `self-hosted, linux, x64, auris-pc`.
Heavy cargo jobs — currently the `cargo-mutants` shard legs in
`mutants.yml` — use `runs-on: [self-hosted, linux, x64, auris-pc]`: no GitHub
minutes, no queue, and `rust-cache` + `CARGO_INCREMENTAL=1` persist between
jobs on the same machine.

```bash
# one-time setup (systemd services inside WSL, survive reboots)
GITHUB_TOKEN=ghp_... ./tools/selfhosted-runner-setup.sh   # 4 agents by default
systemctl --user -M mjcc@ status auris-runner@1           # or: systemctl status auris-runner@1
```

- Fork PRs never land here: the mutants job has
  `if: github.event.pull_request.head.repo.fork == false` — they keep
  `ubuntu-latest`.
- A mutant in an infinite loop cannot OOM the host: the step sets
  `ulimit -d 6291456` (6 GB).
- WSL `/tmp` is a 23 GB tmpfs, too small for 4 parallel debug builds:
  the job sets `TMPDIR=/home/mjcc/auris-mutants-tmp` (native ext4 inside the
  WSL VM — `/mnt/c` DrvFs would be far too slow for rustc's small files).
- One debug shard is ~40 GB and 4 legs run concurrently (~160 GB): a systemd
  timer (`auris-mutants-purge.timer`, installed by `tools/selfhosted-runner-setup.sh`)
  purges `cargo-mutants-*` dirs older than 45 min and unused (fuser check)
  every 15 min, so cancelled legs never fill the disk. Compact the VHDX when
  the pool is idle: `wsl --shutdown` then `diskpart` → `select vdisk file=...
  ext4.vhdx` → `compact`.
- To retire a pool: `systemctl disable --now auris-runner@1..4`, delete the
  runners in repo Settings → Actions → Runners, and revert `runs-on`.

## 2. GitLab runner (for the mirror project)

Register a runner on `gitlab.com/maxime.cordeiro1/auris` (Project → Settings
→ CI/CD → Runners → New project runner):

```bash
# Linux VM or the Windows box (shell executor)
gitlab-runner register --url https://gitlab.com --registration-token <TOKEN> \
  --executor shell --tag-list self-hosted,linux --description "backup-runner"
gitlab-runner install ; gitlab-runner start
```

Then uncomment `tags: [self-hosted, linux]` on the heavy jobs of
`.gitlab-ci.yml` (or on `sync-from-github`) so they never wait for the
shared-runners quota. The `sync-from-github` job is the priority one: it
keeps the mirror up to date even when the quota is exhausted.

## 3. When to switch

| Symptom | Action |
|---|---|
| GitHub Actions minutes running out | move `e2e`/`fuzz`/nix jobs to `[self-hosted, windows]` |
| GitLab schedule pipelines fail with `ci_quota_exceeded` | tag `sync-from-github` + heavy jobs with the self-hosted runner |
| Runner machine offline | jobs fall back to hosted runners (or fail visibly — never silently skip the mirror) |

## 4. Security baseline

- Runner accounts: no admin rights, no access to the password manager.
- Tokens live in the OS service account / GitLab runner config, never in the
  repo (the `GITLAB_MIRROR_TOKEN` GitHub secret is only readable by the
  `mirror.yml` workflow).
- Ephemeral runners where possible; rotate registration tokens after a leak.
