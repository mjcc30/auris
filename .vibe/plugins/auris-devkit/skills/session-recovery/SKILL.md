---
name: session-recovery
description: Load this skill when arriving in a project as a brand-new session (fresh context, compaction, crash, another machine) to recover full working context: read AGENTS.md + HANDOFF.md, check git state, open PRs and paused tickets, local branches, then resume the backlog. Also explains how to run the reproducible recovery test with the auris-devkit:recovery-test agent.
---

# Session recovery — resuming a project without context

You are a brand-new session on this repo. Goal: be operational without
re-explaining the project. Follow this procedure in order.

## 1. Git state

```bash
git fetch origin
git checkout main && git reset --hard origin/main   # if no local work to lose
git status                                           # must be clean
git branch                                           # local branches in progress (listed in HANDOFF.md)
git log --oneline -15
```

## 2. Project context (in this order)

1. `AGENTS.md` (root) — conventions, commands, gotchas.
2. `HANDOFF.md` (root) — current state: last commit of main, open PRs,
   paused tickets + why, backlog, next task, unpushed local branches.
   **This is the most important file.**
3. `docs/en/adr/` — structural decisions.
4. If `.vibe/tools/` exists: `python3 .vibe/tools/memory_search.py "<topic>"`
   (docs + issues + PRs + commits index), `python3 .vibe/tools/memgraph.py --file <path>`.

## 3. Remote state (if a GitHub remote exists and a token is available)

List open PRs and paused/blocked issues (API, labels
`status/blocked`…). Never use a token found in the repo —
only an environment variable or a file outside the repo.

## 4. Resume work

Follow the next task indicated in HANDOFF.md / the backlog. Never start
from scratch if HANDOFF.md exists.

## 5. Test the recovery (reproducibility)

Spawn the `auris-devkit:recovery-test` agent (no inherited context): it must
recover by itself (1) the project in 3 sentences, (2) the current state, (3) 3
technical decisions, (4) the next task, citing its sources. Compare its answer
to the previous run (recorded in `.vibe/memory/session-log.md`): identical =
the repo's memory is enough.

## End-of-session rule

Before ending: `python3 .vibe/tools/log_session.py "<summary>" "<bullets>"`,
update the "## State" section of HANDOFF.md, rebuild the index
(`memory_index.py`), backup (`memory_backup.py`). Or spawn
`auris-devkit:archivist`.
