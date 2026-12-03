---
name: project-memory-method
description: Anti-amnesia project memory method (3 axes), reproducible recovery test and quality A/B test fresh session vs current session. Proven on the Auris project (2/2 identical recovery tests, A/B won by the fresh session).
display_name: Project memory method
icon: brain
---

# Project memory method (anti-amnesia)

Goal: any session (agent, LLM, human), even a completely fresh one, must be
able to understand the project, recover its owner's intentions, know the
technical decisions and resume work without reinventing the project.

## The 3 axes

| Axis | What | Where |
|---|---|---|
| Short term | Current state + recovery procedure | `HANDOFF.md` (root), `AGENTS.md` — read first, HANDOFF updated last in every session |
| Medium term | Search index (docs + issues + PRs + commits), knowledge graph, session log | `.vibe/memory/` (gitignored, local-only, never pushed) + `.vibe/tools/` (versioned) + off-repo backup |
| Long term | Several models/agents sharing knowledge via the versioned repo | devkit plugin skills/agents/hooks, ADRs in `docs/en/adr/`, recovery tests |

## Rules

- Structural decision → ADR (`docs/en/adr/`) + reference in an issue.
- Session end → `log_session.py` + `HANDOFF.md` update + memory backup.
- No secrets in git or in the memory, even encrypted (eternal history).
- The plugin's `session_start` hook automatically injects the state (HANDOFF.md)
  into each new session.

## Recovery test (replay often)

Spawn the `auris-devkit:recovery-test` agent (no inherited context) with its
built-in prompt, or open a new conversation and ask without help:
recover (1) the project in 3 sentences, (2) the current state, (3) 3 technical
decisions, (4) the next task — citing the files read.

Success = the 4 points recovered, sources cited. Compare with the previous run:
2 identical runs = reproducible. Record the result in
`.vibe/memory/session-log.md`.

## Quality A/B test (fresh session vs current session)

Give the same real backlog task to (a) a fresh agent with no context and
(b) the current session: compare scope, tests written, checks run.
On Auris (#216, PlayerBar a11y slice), the fresh session produced a strictly
larger and better-tested result — the knowledge encoded in the repo is enough
to match/beat the original session.

## Honest limits

Reasoning that was never written down is not replayable. What is replayable:
state, decisions, conventions, procedures, backlog — everything that makes
code quality.
