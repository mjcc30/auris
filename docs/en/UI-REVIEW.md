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

## One-click PR preview (#480)

Every PR touching `ui/**` is built by `.github/workflows/pr-preview.yml` in
**demo mode** (`VITE_DEMO=1 VITE_BASE=/auris/pr/<n>/ npm run build`) and deployed
to GitHub Pages under `/pr/<n>/`:

- **PR URL**: `https://mjcc30.github.io/auris/pr/<n>/` — posted automatically as
  a PR comment (marker `<!-- auris-pr-preview -->`, idempotent via
  `tools/pr-comment.mjs`).
- **Main URL**: `https://mjcc30.github.io/auris/pr/main/` — open both side by
  side to compare **v1 vs v2 in one click**.
- **Index**: `https://mjcc30.github.io/auris/pr/` lists the active previews.

**Deployment environment**: PR previews deploy through a dedicated
`pr-preview` GitHub environment (created once, **no branch policy**), because
the `github-pages` environment is restricted to `main`/`gh-pages` by a protection
rule. `pages.yml` (main deploys) keeps using `github-pages`. Preview artifacts
`pr-preview-<n>` are downloaded by `tools/pages-assemble.mjs` itself through the
GitHub API (all runs, not just the current one), so previews survive deployments
triggered by `main`. The workflow can also be triggered manually
(`workflow_dispatch`, input `pr_number`) to validate the pipeline on its own
branch — a workflow added by a PR does not run on that PR's `pull_request` event.

**Demo mode** (Pages only serves static files, there is no backend): `/api/*`
responses are replayed from `__demo__/manifest.json` (167 routes recorded at
build time by `ui/e2e/record-mock.mjs` from the e2e mock), covers serve a
placeholder PNG (`__demo__/cover.png`), the WebSocket is disabled and mutations
answer `200 {}`: the preview is for **reviewing the UI**, not for listening to
music. Static SPA: on reload, restart from the preview root (`/pr/<n>/`).

**Cleanup**: when a PR closes, `/pr/<n>/` disappears on the next site deployment
(reassembled from open PRs only by `tools/pages-assemble.mjs`) and the CI artifact
`pr-preview-<n>` is deleted (best-effort). Cost: zero (free Pages, 30-day
artifacts).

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

## Human review checklist — Nielsen heuristics + SUS (#482)

Every UI PR embeds this checklist (filled in for the changed views) together
with the before/after captures. It complements the automated gates (visual
diff, a11y, e2e) — it is **not** run in CI.

### Nielsen's 10 heuristics (filled for Search v2, #477)

| # | Heuristic | Search v2 verdict |
| --- | --- | --- |
| 1 | System status visible | "Searching…" while loading, result counter "N results for “q”", empty state with a suggestion |
| 2 | Match the real world | Category chips with counters (like torrent sites); explicit sort labels ("Title A→Z", "Longest first") |
| 3 | User control & freedom | Enter or button submits; chips toggle category/source; dice = random query |
| 4 | Consistency & standards | Same chip/select/card components as the rest of the app; title in the topbar like every view (no duplicate h1) |
| 5 | Error prevention | Empty query does nothing; a category with 0 results falls back to "All"; format filter hidden when there is a single format |
| 6 | Recognition over recall | Placeholder lists what is searchable ("Track, album, artist, radio…"); chip counters visible before clicking |
| 7 | Flexibility & efficiency | Enter submits, autofocus on the field, filters combinable (category × sort × format) |
| 8 | Aesthetic & minimalist design | Compact bar (no giant hero, no redundant title); only non-empty groups shown; "See more (N remaining)" keeps the page short |
| 9 | Help users recognize & recover | Empty state suggests another keyword or source |
| 10 | Help & documentation | Placeholder + aria-labels; this document |

### SUS questionnaire (10 items, 1–5)

Asked to real users after a session. Score = (Σ odd−1 + Σ 5−even) × 2.5, on a
/100 scale; ≥ 68 is above average.

1. I would use Auris frequently.
2. The app is unnecessarily complex. (R)
3. The app was easy to use.
4. I would need support to use it. (R)
5. Functions are well integrated.
6. There was too much inconsistency. (R)
7. Most people would learn it quickly.
8. The app felt cumbersome. (R)
9. I felt confident using it.
10. I had to learn a lot before using it. (R)

Score for #477: **pending real users** — filled in after the first user
sessions; the PR is validated on heuristics + e2e + visual diff.
