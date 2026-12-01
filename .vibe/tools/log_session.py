#!/usr/bin/env python3
"""Ajoute une entrée au log de session (.vibe/memory/session-log.md).

Usage :
  python3 .vibe/tools/log_session.py "résumé de la session" ["PR #228 mergée", "ticket #219 en pause"]
"""
import os
import sys
from datetime import datetime, timezone

HERE = os.path.dirname(os.path.abspath(__file__))
LOG = os.path.join(HERE, "..", "memory", "session-log.md")

HEADER = """# Log de session — mémoire vivante du projet

Chaque session (humaine ou agent) ajoute une entrée en fin de fichier via
`python3 .vibe/tools/log_session.py "..."`. Ce fichier est commité : il survit
à la perte de session et complète HANDOFF.md (état) par l'historique (décisions).

"""


def main():
    if len(sys.argv) < 2:
        print(__doc__)
        return 1
    summary = sys.argv[1]
    bullets = sys.argv[2:]
    if not os.path.exists(LOG):
        with open(LOG, "w", encoding="utf-8") as f:
            f.write(HEADER)
    now = datetime.now(timezone.utc).strftime("%Y-%m-%d %H:%M UTC")
    entry = f"\n## {now}\n\n{summary}\n"
    for b in bullets:
        entry += f"- {b}\n"
    with open(LOG, "a", encoding="utf-8") as f:
        f.write(entry)
    print(f"entrée ajoutée à {LOG}")
    return 0


if __name__ == "__main__":
    sys.exit(main())
