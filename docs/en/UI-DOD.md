# UI PR definition of done — human layer: Nielsen heuristics + SUS (#482)

The [CI-ratcheted UX/UI/DX score](UXDX-SCORE.md) measures what is automatable
(axe, Web Vitals, coverage, visual diff, bundle). It cannot measure "the user
should not have to think". That human layer is formalized here — documented,
reproducible, but **deliberately kept out of the CI score**: a SUS or
heuristic score only makes sense across several PRs, with real users, never as
an automatic gate number.

## Scope

Any PR touching `ui/` (component, view, style, visible i18n) must complete the
heuristic review below **per modified view**, in the PR body.

## 1. Heuristic review (Nielsen, 10 heuristics) — per modified view

Copy the template from [`templates/heuristic-review.md`](templates/heuristic-review.md): for each
modified view, Nielsen's 10 heuristics are reviewed, each observed violation
gets a **severity 0–4** (Nielsen scale) and a **link to the capture**
(before/after on the `pr-screenshots` branch, see
[UI-REVIEW.md](UI-REVIEW.md)):

| Severity | Meaning | Consequence |
| --- | --- | --- |
| 0 | not a usability problem | nothing |
| 1 | cosmetic | can wait |
| 2 | minor | fix if time permits |
| 3 | major | must be fixed in the PR |
| 4 | catastrophe | **blocks the PR** if unjustified |

**Blocking rule**: an unjustified severity-4 violation blocks the PR (human
gate mjcc30 — the same gate as the screenshot review, root
[AGENTS.md](https://github.com/mjcc30/auris/blob/main/AGENTS.md) workflow 5).
A justified severity 4 (documented technical constraint, validated design)
must carry its written justification in the review table.

## 2. SUS (System Usability Scale) — template + collection method

After a user session on the modified views, the standard SUS (10 questions,
1–5 scale) yields a score /100:

- odd items (1, 3, 5, 7, 9): contribution = answer − 1;
- even items (2, 4, 6, 8, 10): contribution = 5 − answer;
- SUS score = sum of contributions × 2.5 (0–100).

**Collection method** (template in [`templates/heuristic-review.md`](templates/heuristic-review.md),
SUS section):

1. 5–8 testers, product user profile (music listening on NAS / radio / cloud).
2. 3–5 scripted tasks covering **only the views modified** by the PR
   (e.g. "find and play a FLAC album from the NAS").
3. Moderated or recorded session (screenshots + video), then SUS filled at
   the end of the session, out of the moderator's presence.
4. The result (score + link to the session report) goes into the **SUS
   history** below — never into the CI score.

### SUS score history (trend)

| Date | PR | Modified views | n testers | SUS score /100 | Report |
| --- | --- | --- | --- | --- | --- |
| — | — | no score collected yet | — | — | — |

Reading rule: a SUS score < 68 is "below average" (Bangor et al.); the trend
is read across several PRs, never PR by PR.

## Links

- [UX/UI/DX score (CI ratchet)](UXDX-SCORE.md) — the automatable layer.
- [Visual review of UI PRs](UI-REVIEW.md) — hosted before/after captures
  (Actions + `pr-screenshots` branch, no new server).
- [AGENTS.md](https://github.com/mjcc30/auris/blob/main/AGENTS.md) — PR
  workflow, mjcc30 human gate for `ui/` PRs.
