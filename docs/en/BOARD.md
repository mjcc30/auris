# Kanban — how we work

GitHub Projects v2 board: **https://github.com/users/mjcc30/projects/2**
/view **Kanban** (board layout, columns = "Status" field).

## Columns ("Status" field)

| Column | Meaning |
|---|---|
| Backlog | unprioritized idea/ticket |
| Ready | ready to start (Definition of Ready met) |
| In progress | someone is working on it (1 ticket per person max) |
| Review | PR open, under review |
| Done | merged / delivered |
| Blocked | blocked, say why in a comment |

## Rules

- **Labels = source of truth**: every issue/PR has a `status/*` label reflecting
  its column (both are maintained by hand; on divergence, the label wins).
- **Definition of Ready**: a ticket in `Ready` = clear user story, acceptance
  criteria, estimate (S/M/L), no blocking dependency.
- **Definition of Done**: code merged on `main`, green CI tests, coverage
  maintained, docs up to date, ticket moved to `Done`.
- **Triage**: backlog review every Monday (30 min) — we prioritize, label
  `prio/p0..p3`, move tickets to `Ready`.
- WIP limit: 1 `In progress` ticket per person.

## Useful links

- All open: https://github.com/mjcc30/auris/issues
- In progress: https://github.com/mjcc30/auris/issues?q=label%3Astatus%2Fin-progress
- In review: https://github.com/mjcc30/auris/pulls?q=label%3Astatus%2Freview
- By milestone: milestones on https://github.com/mjcc30/auris/milestones
- Good first ticket: https://github.com/mjcc30/auris/issues?q=label%3A%22good+first+issue%22
