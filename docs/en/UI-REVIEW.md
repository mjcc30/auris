# Visual review of UI PRs (100 % self-hosted)

How to compare **v1 (main) vs v2 (PR branch) in one click**, with a quantified
verdict — no paid service (no Chromatic/Argos/Percy): GitHub Actions runners
+ git storage (branch `pr-screenshots`) + CI artifacts.

## The pipeline (#322 + #478)

`Actions → PR screenshots → Run workflow` (input `pr_number`) runs
`.github/workflows/pr-screenshots.yml`:

1. **After captures**: build of the PR head + `node e2e/screenshots.mjs`
   (standard views: `home`, `browse`, `browse-source`, `sources`, `queue`,
   `radios`, `settings`, plus `issue-<N>` when a scenario exists) → `/tmp/shots-after`.
2. **Before captures**: build of `main` in a *worktree* (the main checkout stays
   on the PR) → `/tmp/shots-before`.
3. **Quantified diff** (#478): `node e2e/visual-diff.mjs --before … --after …`
   compares each view with **pixelmatch** and produces:
   - `pr-<n>/diff/<view>.png`: the "after" image with changed pixels highlighted;
   - `pr-<n>/visual-diff.json`: `{threshold_pct, views:[{view, pct, ok, status}]}`;
   - a CI artifact `pr-<n>-visual-diff` (PNGs + JSON, 30 days).
4. **Idempotent PR comment**: table `view → % changed pixels → threshold →
   status (OK/regression) → diff link`, posted or updated via
   `tools/pr-comment.mjs` (marker `<!-- auris-visual-diff -->`: a single
   comment, never spam).

Everything is pushed to the `pr-screenshots` branch: `pr-<n>/{before,after,diff}/`
and `pr-<n>/visual-diff.json`, addressable as raw:
`https://raw.githubusercontent.com/mjcc30/auris/pr-screenshots/pr-<n>/after/home.png`
(raw may lag ~20 s after a push).

## Reading the verdict

- **Threshold**: 0.5 % changed pixels per view (1600×900). A view above it is
  a `regression`; the PR must justify the change (validated design) or fix it.
- **Edge cases**: added/removed view → 100 % (status `added`/`removed`); different
  image sizes → the extra area counts as changed.
- **Noise**: before/after captures run in the same job, but animation timing can
  shift a few pixels: the score tolerates one view above threshold (15-point
  margin, see `UXDX-SCORE.md`).

## Feeding the UX/UI/DX score (#479)

The CI job `uxdx-score` fetches `pr-screenshots/pr-<n>/visual-diff.json` (when
published) and injects it as the `visual-diff` input (category **UI**) of the
score. When not published, the input is `missing` and **skipped by the ratchet**.

## Replay locally

```bash
cd ui && npm ci && npm run build
node e2e/screenshots.mjs --out /tmp/after --port 4173        # current build
# build main in a worktree, then:
node e2e/screenshots.mjs --out /tmp/before --port 4174
node e2e/visual-diff.mjs --before /tmp/before --after /tmp/after \
  --out /tmp/diff --json /tmp/visual-diff.json --threshold 0.5 [--strict]
npm run test:scripts    # node:test suite for e2e/visual-diff.mjs (ui/tests/)
```

`--strict` exits 1 when any view exceeds the threshold (useful locally before
pushing).
