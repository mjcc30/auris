# UX/UI/DX score — front quality ratchet (#479)

Auris measures its front with a composite **0–100 score**, enforced by a
ratchet in CI. It is 100% self-hosted: no paid SaaS, everything runs on
GitHub Actions runners, GitHub Pages and git itself (see
[Self-hosted runners](RUNNERS.md) for the fallback runner pool).

There is no off-the-shelf "UX score" product — this score is built on
measurable building blocks (axe-core, Web Vitals, vitest coverage, bundle
size, e2e coverage) plus the human layer (Nielsen heuristics + SUS) which is
documented but deliberately **not** scored in CI (#482).

## Formula

```
global = 0.4 * UX + 0.3 * UI + 0.3 * DX
```

| Category | Weight | Inputs (each 0–100) |
| --- | --- | --- |
| UX | 0.4 | axe violations (impact-weighted), console/page errors, duplicated visible labels per view, Web Vitals (LCP/INP/CLS), horizontal overflow per view (412px + 1600px) |
| UI | 0.3 | visual diff vs main (% pixels changed per view, #478), first-screen bundle (gzip bytes, budget #177) |
| DX | 0.3 | vitest coverage (stmts/branches/functions/lines), % of views with a dedicated e2e spec, i18n audit OK, comments-EN ratchet OK |

Penalties: axe critical 10 / serious 5 / moderate 2 / minor 1 point per
violation; console error 10; duplicated label 5; overflowing view 20.
Web Vitals are linear between the "good" and "poor" Core Web Vitals
thresholds (LCP 2500/4000 ms, INP 200/500 ms, CLS 0.1/0.25). Bundle is linear
between 250 kB (100) and 400 kB gzip (0).

A **missing input is an explicit 0 and is flagged `missing`** in the report —
never a crash. This is how the score worked before every producer landed
(e.g. `visual-diff.json` before #478).

## Artifacts (JSON inputs)

Produced by `ui/e2e/uxdx.spec.ts` (axe/console/labels/perf/overflow), the
vitest coverage run, `tools/bundle-budget.py --json`, `tools/i18n-audit.py`
and `tools/lint-comments-en.py`, all uploaded as the `uxdx-artifacts` and
`coverage-summary` CI artifacts into `ui/uxdx-artifacts/`:

| File | Shape |
| --- | --- |
| `axe.json` | `{"screens":[{"name":str,"violations":[{"id":str,"impact":str}]}]}` |
| `console.json` | `{"views":[{"view":str,"errors":[str]}]}` |
| `labels.json` | `{"views":[{"view":str,"duplicates":[{"text":str,"count":int}]}]}` |
| `perf.json` | `{"lcp_ms":float,"inp_ms":float,"cls":float}` |
| `overflow.json` | `{"views":[{"view":str,"overflow":bool}]}` |
| `visual-diff.json` | `{"threshold_pct":float,"views":[{"view":str,"pct":float}]}` — published on the `pr-screenshots` branch by the PR screenshots workflow (#478, see [UI-REVIEW.md](UI-REVIEW.md)); fetched by the `uxdx-score` job. Missing = skipped by the ratchet |
| `bundle.json` | `{"first_screen_gzip_bytes":int}` |
| `coverage.json` | vitest `coverage-summary.json` (`total`) or flat pcts |
| `i18n.json` / `comments-en.json` | `{"ok":bool}` |

## Ratchet

`tools/uxdx-baseline.json` holds the accepted score (global, categories and
per-input). The ratchet is **per input**: the `uxdx-score` CI job fails when an
input drops below `baseline - noise - tolerance`. Deterministic inputs
(coverage, views-e2e, bundle, labels, overflow, i18n, comments-en)
keep a noise margin of 0; the runner-dependent inputs (axe, console, perf)
get a margin (`NOISE` in `tools/uxdx_score.py`: axe 10, console 30, perf 10
points), and visual-diff gets 15 (one view out of ~7 above threshold = animation
timing noise), so CI flakiness does not block while real regressions do.
A **missing** input (e.g. `visual-diff.json` not published for this PR) is
skipped by the ratchet and flagged `missing` in the report. The job
posts the score table as a PR comment even on failure, then fails via a
marker file (`.uxdx-regression`):

```
python3 tools/uxdx_score.py --artifacts ui/uxdx-artifacts --dist ui/dist \
    --views-dir ui/src/views --specs-dir ui/e2e \
    --baseline tools/uxdx-baseline.json --report uxdx-report.md \
    --history tools/uxdx-history.jsonl --ratchet-history
```

The deterministic inputs are also compared with the last score of `main`, read
from the `uxdx-history` branch (#1205), on pull requests as on `main`: a fall
is red before the merge, and the PR comment names the input, the commit of
`main` and both figures. If that branch cannot be fetched, a pull request is
only compared with the baseline. `--write` does not lift this comparison: a
fall that is wanted stays red until the history is corrected by hand.

Refresh the baseline after an accepted change (same pattern as
`tools/mutants-ratchet.py`):

```
python3 tools/uxdx_score.py --write
```

On every PR the job posts the score table as a PR comment; on `main` it also
appends one line to the history, pushed by `github-actions[bot]` to the
`uxdx-history` data branch (never to the protected `main`, #648) so the trend
is visible in git. `tools/uxdx-history.jsonl` in the repository only seeds
that branch the first time.

The scorer itself is stdlib Python with unit tests:
`python3 -m unittest discover -s tools -p 'test_*.py'`.

## Coverage ratchet (parallel)

`ui/vite.config.ts` `coverage.thresholds` are a coarse floor: 35/35/25/35%
(statements/branches/functions/lines), a little under the 37.0/41.1/27.3/40.2%
measured when it was set (#1203) — the precise per-input ratchet is the one
above.

## Initial baseline

Seeded on 2026-12-11: **global 74.14** (UX 97.0, UI 50.0 — `visual-diff`
missing until #478, DX 67.8 — coverage 9.6%, 8/13 views with an e2e spec).
