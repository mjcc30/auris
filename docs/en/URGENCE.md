# Emergency procedure — #163

What to do if GitHub (repo or Actions) disappears, if CI minutes run out, or
if GitLab goes down too. The mirror is **gitlab.com/maxime.cordeiro1/auris**
(synced from GitHub by `.github/workflows/mirror.yml` when the
`GITLAB_MIRROR_TOKEN` secret exists, and by the GitLab-side scheduled pipeline
`sync-from-github`, see `.gitlab-ci.yml`).

## Mirror setup checklist (owner-side, one time)

1. GitLab PAT with `write_repository` on gitlab.com/maxime.cordeiro1, stored as
   the **GitHub repo secret `GITLAB_MIRROR_TOKEN`** (never in git). The
   `secrets` context is forbidden in workflow `if:` expressions, so
   `mirror.yml` reads the token via `env:` and skips the push at runtime while
   it is absent — runs stay green either way.
2. On the GitLab mirror project: **Settings > Repository > Protected branches
   > `main`** — unprotect it, or enable "Allowed to force push"
   (`allow_force_push` is currently `false` and rejects the mirror's
   `git push --force` with 403). The mirror rewrites history; force is required.
3. GitLab schedule (pipeline_schedules): no variable needed anymore —
   scheduled pipelines are sync-only BY DEFAULT since !519 (`SYNC=0` disables).
   A self-hosted runner tagged on the project removes the shared-runners quota
   dependency (400 min/mo free tier) — see RUNNERS.md.
4. Verify: push to `main` -> GitHub `mirror.yml` run green and
   `gitlab.com/maxime.cordeiro1/auris` main == GitHub main within minutes.

## 0. Quarterly drill — simulated loss (last run: 2026-12-06)

```bash
git clone https://gitlab.com/maxime.cordeiro1/auris.git /tmp/mirror-test
cd /tmp/mirror-test && git fsck          # integrity
git log --oneline -1                     # compare sha with github.com/mjcc30/auris main
```

2026-12-06 result: clone + `git fsck` OK, mirror at `8d6d5d7` (stale — the
GitLab schedule had lost its `SYNC=1` variable and the shared-runners quota
was exhausted; fixed by the GitHub-side `mirror.yml` push). Since then
(.gitlab-ci.yml): scheduled pipelines are sync-only BY DEFAULT (`SYNC=0`
disables), so a schedule that loses its variables can no longer burn quota
with full CI jobs or leave the mirror stale. Re-run this drill after every
change to the sync setup.

## 1. GitHub repo deleted or account blocked

1. Clone the mirror: `git clone https://gitlab.com/maxime.cordeiro1/auris.git`
   (if GitLab is also down, use the last local clone / the RPi4 copy).
2. Recreate the repo on GitHub (same name `mjcc30/auris` if possible, to keep
   URLs), then `git push --all --force` + `git push --tags --force`.
3. Restore the secrets (`GITLAB_MIRROR_TOKEN`, release tokens, Pages deploy
   key) from the password manager — **never from git history**.
4. Re-enable: Actions, Pages (workflow `pages.yml`), branch protection on
   `main`, webhooks, Discussions.
5. Announce in Discussions #300-style announcement + update HANDOFF.md.

## 2. GitHub Actions unavailable or minutes exhausted

- PRs still get CI on the **GitLab mirror**: `.gitlab-ci.yml` runs on merge
  request events there (fmt, clippy, rust-tests, ui, docs).
- For heavy jobs, route them to a self-hosted runner — see RUNNERS.md.
- The repo itself is unaffected: releases are built by `release.yml` only
  when Actions is back; the RPi4 keeps its installed build and its systemd
  service (auto_update=false by default on the rig).

## 3. GitLab down too

- Source of truth remains any local clone + the GitHub repo itself.
- The RPi4 (192.0.2.59) and dev machines keep working offline; builds are
  reproducible from source (BUILD.md) — no dependency on either forge.

## 4. Secrets hygiene during an incident

- If a token may have leaked (repo made public, runner compromised): revoke
  FIRST on the forge, then rotate, then audit. Never commit a token to git,
  even encrypted — history is forever. See the security-baseline skill.
- `GITLAB_MIRROR_TOKEN` lives only in GitHub secrets and in the GitLab runner
  config; `mirror.yml` skips itself while the secret is absent.
