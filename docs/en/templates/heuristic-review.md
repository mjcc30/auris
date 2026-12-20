# Heuristic review + SUS — template to embed in the body of a UI PR (#482)

Copy this template into the PR body, **one section per modified view**
(view = page or visible component modified by the PR). Fill in every row:
observed violation, severity 0–4 (Nielsen scale), link to the before/after
capture (`pr-screenshots` branch, e.g.
`https://raw.githubusercontent.com/mjcc30/auris/pr-screenshots/pr-<N>/after/<view>.png`).

## View: `<view name>`

Captures: before `<url>` / after `<url>` (PC 1440×900 + Pixel 6 Pro 412×915 +
iPad 820×1180).

| # | Nielsen heuristic | Observed violation | Severity (0–4) | Capture | Justification (mandatory if severity 4) |
| --- | --- | --- | --- | --- | --- |
| 1 | Visibility of system status | | | | |
| 2 | Match between system and the real world | | | | |
| 3 | User control and freedom (undo, way out of errors) | | | | |
| 4 | Consistency and standards | | | | |
| 5 | Error prevention | | | | |
| 6 | Recognition rather than recall (memory) | | | | |
| 7 | Flexibility and efficiency of use | | | | |
| 8 | Aesthetic and minimalist design | | | | |
| 9 | Help users recognize, diagnose and recover from errors | | | | |
| 10 | Help and documentation | | | | |

Severity scale (Nielsen): 0 = not a usability problem;
1 = cosmetic; 2 = minor; 3 = major (fix in the PR);
4 = catastrophe (**blocks the PR if unjustified** — human gate, mjcc30).

## SUS — session report

- Date: `<yyyy-mm-dd>` — PR: `<N>` — views tested: `<list>`
- Testers: `<n>` (profile: NAS / radio / cloud listener)
- Scripted tasks: `<3–5 tasks covering the modified views>`
- Session report (captures/video): `<url>`
- Individual scores (1–5), then SUS /100:

| Q1 | Q2 | Q3 | Q4 | Q5 | Q6 | Q7 | Q8 | Q9 | Q10 | SUS /100 |
| --- | --- | --- | --- | --- | --- | --- | --- | --- | --- | --- |
| | | | | | | | | | | |

SUS questions reminder (scale 1 = "strongly disagree" … 5 = "strongly
agree"):

1. I think that I would like to use this system frequently.
2. I found the system unnecessarily complex.
3. I thought the system was easy to use.
4. I think that I would need the support of a technical person to be able to use this system.
5. I found the various functions in this system were well integrated.
6. I thought there was too much inconsistency in this system.
7. I would imagine that most people would learn to use this system very quickly.
8. I found the system very cumbersome to use.
9. I felt very confident using the system.
10. I needed to learn a lot of things before I could get going with this system.

Computation: contributions = (Q1−1) + (5−Q2) + (Q3−1) + (5−Q4) + (Q5−1) +
(5−Q6) + (Q7−1) + (5−Q8) + (Q9−1) + (5−Q10); **SUS = contributions × 2.5**.

The aggregated score is recorded in the SUS history of
[`docs/en/UI-DOD.md`](../UI-DOD.md) — never in the CI score.
