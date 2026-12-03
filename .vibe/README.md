# Auris project memory — `.vibe/`

Goal: **any Mistral Vibe session, even a completely fresh one, must be able
to understand Auris, recover its owner's intentions, know the technical
decisions and resume work without reinventing the project.** The **tools**
memory lives in the repo (`.vibe/tools/`, `README.md` — public).
The memory data (`.vibe/memory/`: index, graph, session log) is
**gitignored: local only, never pushed**, with off-repo backup
via `python3 .vibe/tools/memory_backup.py` (to `~/Documents/GitHub/auris-memory-backup/`).
Rule: nothing sensitive in git, even encrypted (history is eternal).

## Vibe devkit — everything Mistral Vibe can do, applied here

Inventory of Vibe capabilities (v3.2.0) and where each is configured in this repo:

| Vibe capability | Where here | Notes |
|---|---|---|
| Project skills | `.vibe/skills/auris-pr-workflow/` | + skills of the `auris-devkit:*` plugin (session-recovery, project-memory, safe-pr-workflow, security-baseline) |
| User skills | `~/.vibe/skills/` | e.g. `reverse-engineer-anything` |
| Plugin (Agent Plugins 1.0) | `.vibe/plugins/auris-devkit/` | skills + agents + session_start hook + knowledge + connectors.json; reusable in any project via `tools/bootstrap_devkit.py` |
| User plugin (security) | `vibe-security` (enabled in `~/.vibe/config.toml`) | security review method knowledge (sources/sinks/authz) |
| Session agents | `~/.vibe/agents/*.toml`, `--agent`, `default_agent` | selectable profiles (no custom ones for now) |
| Subagents | plugin's `ai.mistral.vibe/agents/`: `auris-devkit:reviewer`, `auris-devkit:recovery-test`, `auris-devkit:archivist` + built-in `explore` | spawnable by the model, built-in tools only |
| Hooks | `.vibe/plugins/auris-devkit/ai.mistral.vibe/hooks.toml` (session_start → context injection); home-made git hooks in `.githooks/` | `~/.vibe/hooks.toml` also possible |
| MCP servers | `~/.vibe/config.toml` `[[mcp_servers]]`: context7, playwright, docker, rea | add: `vibe mcp add …` |
| Mistral connectors | auto-discovered (`enable_connectors`), e.g. github, gmail, gdrive, calendar, figma | declared in the plugin via `connectors.json` |
| Project memory (custom) | `.vibe/memory/` + `.vibe/tools/` + `HANDOFF.md` | see below |
| Multiple models | `~/.vibe/config.toml` `[[models]]`: mistral-large-4 (default), mistral-medium-3.5, devstral-small, local | an agent/subagent can set its `active_model` (e.g. cheap model for recovery tests) |
| Goals | Vibe `/goal` | session objective tracked across turns |
| Worktrees | skill `vibe:worktree` (`$VIBE_HOME/worktrees`) | isolated branches for parallel agents |
| Session logging | `~/.vibe/logs/session/` (config `session_logging`) | auto titles, resume with `--resume <id>` |
| Project config | `.vibe/config.toml` (trusted folder) | overrides the user config for this repo |

## Bootstrap in a new project

```bash
# from a checkout of this repo:
python3 tools/bootstrap_devkit.py /path/to/new-project
# then in Vibe: trust the folder + /reload, and
python3 .vibe/tools/memory_index.py   # initial index
```

The script copies the `.vibe/plugins/auris-devkit/` plugin, the
`.vibe/tools/` tools, the git hooks `.githooks/` (+ `core.hooksPath`), adds
the devkit section to `AGENTS.md`, creates a minimal `HANDOFF.md` and
gitignores `.vibe/memory/`.

## The 3 axes

| Axis | What | Where |
|---|---|---|
| Short term — recover the exact context | Current state + recovery procedure | `HANDOFF.md` (root), `AGENTS.md` |
| Medium term — permanent, autonomous memory | Search index (docs + issues + PRs + commits), knowledge graph, session log | `.vibe/memory/` + `.vibe/tools/` |
| Long term — several models/agents together | Specialized agents share their knowledge via this repo (versioned shared memory); recovery test by a fresh agent | this README + `session-log.md` + devkit plugin |

## Usage

```bash
# 1. At session start: read the current state
cat HANDOFF.md            # state, workflow, recovery procedure
# 2. Search the whole memory (docs, issues, PRs, commits)
python3 .vibe/tools/memory_search.py "scrollbar theme"
python3 .vibe/tools/memory_search.py "license bypass" --kind issue
# 3. Knowledge graph (who touches what, which related tickets)
python3 .vibe/tools/memgraph.py --file ui/src/App.tsx
python3 .vibe/tools/memgraph.py --related 219
# 4. At session end: log what was done + update HANDOFF.md
python3 .vibe/tools/log_session.py "summary" "PR #228 merged" "#219 paused"
# 5. Rebuild the index (after issue/doc changes or periodically)
python3 .vibe/tools/memory_index.py
# local off-repo backup (never pushed):
python3 .vibe/tools/memory_backup.py
```

## Recovery test (replay often)

Spawn the agent **`auris-devkit:recovery-test`** (no inherited context) — its
built-in prompt asks to recover: (1) the project in 3 sentences, (2) the current
state (last commit of main, open PRs, paused tickets + why),
(3) 3 recent technical decisions, (4) the next task, citing the
files read.

Success criteria: the 4 points recovered, sources cited (HANDOFF.md /
AGENTS.md / API). Compare with the previous run: identical = reproducible.
Auris results to date: 2/2 identical runs (recovery-test-2/-3) + 1
A/B test won by the fresh session (see session-log). Record each test
in `.vibe/memory/session-log.md`.

## Rules

- Any structural decision goes into `docs/en/adr/` (ADR) and is referenced
  in an issue.
- Every session ends with: `log_session.py` + `HANDOFF.md` update.
- CI checks the presence of `HANDOFF.md` and the
  `memory_index.py --ci` smoke test (`.github/workflows/memory.yml`); the
  `.vibe/memory/` data stays local.
- No secrets in `.vibe/` (the PAT stays out of the repo: `/tmp/tok.txt` or
  `GITHUB_TOKEN`).
