# Auris Devkit — reusable Vibe plugin

This plugin packages the whole "anti-amnesia + security + workflow" toolkit developed
on the Auris project, in the native **Agent Plugins 1.0** format, so it can be installed
as-is in any other Vibe project.

## Contents

| Component | Path | Role |
|---|---|---|
| Skills | `skills/*/SKILL.md` | `auris-devkit:session-recovery`, `auris-devkit:project-memory`, `auris-devkit:safe-pr-workflow`, `auris-devkit:security-baseline` |
| Subagents | `ai.mistral.vibe/agents/*.toml` | `auris-devkit:reviewer`, `auris-devkit:recovery-test`, `auris-devkit:archivist` (spawnable by the model) |
| Hook | `ai.mistral.vibe/hooks.toml` | `session_start`: injects the project state (HANDOFF.md + session-log tail) into the context of each new session |
| Knowledge | `ai.mistral.vibe/knowledge/*/KNOWLEDGE.md` | project memory method, security baseline |
| Connectors | `connectors.json` | declaration of the github connector (useful tools) |
| Hook script | `scripts/session_context.py` | helper for the session_start hook (lightweight, fail-open) |

## Install in a new project

From a checkout of the Auris repo:

```bash
python3 tools/bootstrap_devkit.py /path/to/new-project
```

The script copies the plugin to `<project>/.vibe/plugins/auris-devkit/`, the memory
tools to `<project>/.vibe/tools/`, the git hooks to `<project>/.githooks/`
(+ `git config core.hooksPath .githooks`), adds the devkit section to `AGENTS.md`,
creates a minimal `HANDOFF.md` if absent, and adds `.vibe/memory/` to `.gitignore`.

Or manually:

```bash
mkdir -p <project>/.vibe/plugins
cp -r .vibe/plugins/auris-devkit <project>/.vibe/plugins/
cp -r .vibe/tools <project>/.vibe/tools/
cp -r .githooks <project>/.githooks/
git -C <project> config core.hooksPath .githooks
echo ".vibe/memory/" >> <project>/.gitignore
```

Then, in Vibe: **trust** the project folder, then `/reload` (or new session).
The `session_start` hook then automatically injects the state read from `HANDOFF.md`
(if it exists) when each session opens.

## Conventions expected in the target project

- `HANDOFF.md` at the root: current state, workflow, recovery procedure (read
  first / updated last in every session).
- `AGENTS.md` at the root: project conventions (auto-discovered by Vibe).
- `.vibe/tools/`: memory scripts (`memory_index.py`, `memory_search.py`,
  `memgraph.py`, `log_session.py`, `memory_backup.py`).
- `.vibe/memory/`: memory data, **gitignored, never pushed**, off-repo backup.
- `.githooks/`: pre-commit/pre-push secret-leak prevention + conventional commit-msg.

## Absolute security rules

No secret in git, even encrypted (history is eternal). Secrets live
outside the repo: environment variables, `~/.vibe/.env` (never read by the agent),
GitHub Secrets, external manager (SOPS + KMS…). See the
`auris-devkit:security-baseline` skill and knowledge.
