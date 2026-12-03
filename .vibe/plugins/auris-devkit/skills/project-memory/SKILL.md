---
name: project-memory
description: Load this skill to use or maintain the project's long-term memory system (.vibe/memory + .vibe/tools): build/search the TF-IDF index over docs+issues+PRs+commits, the knowledge graph, session logging, and out-of-repo backups. Data is gitignored and never pushed; no secrets ever enter the memory.
---

# Project memory — `.vibe/memory/` + `.vibe/tools/`

## Principles

- `.vibe/memory/` (index.json, graph.json, session-log.md) is **gitignored:
  local-only, never pushed**. Off-repo backup via `memory_backup.py`.
- `.vibe/tools/` (the scripts) is versioned — that's the public part.
- **No secrets in the memory** (even encrypted), backups included.

## Commands

```bash
# Semantic search across docs + issues + PRs + commits
python3 .vibe/tools/memory_search.py "<query in French or English>"
python3 .vibe/tools/memory_search.py "<query>" --kind issue     # issues/PRs only
python3 .vibe/tools/memory_search.py "<query>" --json

# Knowledge graph
python3 .vibe/tools/memgraph.py --file <file/path>
python3 .vibe/tools/memgraph.py --related <issue/PR number>
python3 .vibe/tools/memgraph.py --node <id>

# Rebuild the index (after doc/issue changes, or periodically)
python3 .vibe/tools/memory_index.py            # build
python3 .vibe/tools/memory_index.py --ci       # validation (CI smoke test)

# Session log (at every session end)
python3 .vibe/tools/log_session.py "<summary>" "<bullet>" "<bullet>"

# Off-repo backup / restore
python3 .vibe/tools/memory_backup.py                 # -> dated folder off-repo
python3 .vibe/tools/memory_backup.py --list
python3 .vibe/tools/memory_backup.py --restore <dir>
```

## What to do when

- Session start: read HANDOFF.md, then `memory_search.py` on the topic of the day.
- Session end: `log_session.py`, HANDOFF.md update, `memory_index.py`,
  `memory_backup.py`.
- Periodic recovery test: see the `auris-devkit:session-recovery` skill.
