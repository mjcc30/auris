#!/usr/bin/env python3
"""session_start hook of the auris-devkit plugin.

Reads the hook's JSON payload on stdin, builds a context block from the
project folder (payload["cwd"]) and prints it on stdout in Vibe's
structured-response format:

    {"hook_specific_output": {"additional_context": "..."}}

- If a HANDOFF.md exists at the project root, its "## State" section is
  injected (capped at ~1600 characters).
- If a .vibe/memory/session-log.md exists, its last lines are injected.
- Permanent pointers (AGENTS.md/HANDOFF.md, memory tools) are always
  added.

Fail-open: any error -> empty stdout, exit 0 (Vibe then ignores the hook).
"""

import json
import os
import sys

MAX_STATE = 1600
MAX_LOG = 800


def read(p, limit):
    try:
        with open(p, encoding="utf-8", errors="replace") as f:
            return f.read(limit)
    except OSError:
        return ""


def state_section(handoff):
    lines = handoff.splitlines()
    out, on = [], False
    for ln in lines:
        if ln.startswith("## "):
            if on:
                break
            on = ln.startswith("## État") or ln.startswith("## State")
            if on:
                out.append(ln)
            continue
        if on:
            out.append(ln)
    return "\n".join(out).strip()


def main():
    try:
        payload = json.load(sys.stdin)
    except Exception:
        return 0
    cwd = payload.get("cwd") or os.getcwd()

    parts = [
        "[auris-devkit — contexte injecté automatiquement à l'ouverture de la session]",
        "Règles : lis AGENTS.md et HANDOFF.md à la racine du projet avant toute action ; "
        "mets HANDOFF.md à jour avant de terminer la session.",
        "Mémoire longue durée si .vibe/tools présent : "
        "python3 .vibe/tools/memory_search.py \"<requête>\" ; log : "
        "python3 .vibe/tools/log_session.py \"résumé\" ; backup : python3 .vibe/tools/memory_backup.py",
    ]

    handoff = read(os.path.join(cwd, "HANDOFF.md"), 20000)
    if handoff:
        sec = state_section(handoff)
        if sec:
            parts.append("--- État courant (extrait de HANDOFF.md) ---\n" + sec[:MAX_STATE])

    log = read(os.path.join(cwd, ".vibe", "memory", "session-log.md"), 20000)
    if log:
        tail = "\n".join(log.splitlines()[-8:]).strip()
        if tail:
            parts.append("--- Dernières entrées du session-log ---\n" + tail[:MAX_LOG])

    print(json.dumps({"hook_specific_output": {"additional_context": "\n".join(parts)}}))
    return 0


if __name__ == "__main__":
    sys.exit(main())
