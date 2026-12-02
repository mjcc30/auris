#!/usr/bin/env python3
"""Installe le devkit auris-devkit dans un autre projet (bootstrap multi-projets).

Usage :
  python3 tools/bootstrap_devkit.py /chemin/du/projet-cible

Copie depuis ce dépôt vers le projet cible :
  - .vibe/plugins/auris-devkit/  -> <cible>/.vibe/plugins/auris-devkit/
  - .vibe/tools/                 -> <cible>/.vibe/tools/
  - .githooks/                   -> <cible>/.githooks/  + git config core.hooksPath
  - section devkit dans AGENTS.md (si absent)
  - HANDOFF.md minimal (si absent)
  - ".vibe/memory/" dans .gitignore (si absent)

Le projet cible doit être un dépôt git. Ensuite, dans Vibe : trust du dossier
puis /reload (ou nouvelle session) pour activer plugin, skills, agents et hook.
"""

import os
import shutil
import subprocess
import sys

HERE = os.path.dirname(os.path.abspath(__file__))
REPO = os.path.dirname(HERE)

AGENTS_SECTION = """
## Devkit Vibe (réutilisable) — `.vibe/plugins/auris-devkit/`

Ce dépôt embarque le plugin Vibe `auris-devkit` (skills `session-recovery`,
`project-memory`, `safe-pr-workflow`, `security-baseline` ; subagents
`reviewer`, `recovery-test`, `archivist` ; hook `session_start` injectant
l'état du projet ; knowledge mémoire + sécurité). Voir
`.vibe/plugins/auris-devkit/README.md`. Toute session neuve peut charger la
skill `auris-devkit:session-recovery`. Règle : lire `HANDOFF.md` en premier,
le mettre à jour en dernier.
"""

HANDOFF_SKELETON = """# HANDOFF.md — reprise après perte de session

**Règle d'or** : toute session sur ce dépôt lit ce fichier en premier et le
met à jour avant de finir (dernier commit de la session).

## État au <date> — main = `<sha>`

- Derniers merges : aucun (bootstrap devkit).
- PRs ouvertes : aucune.
- Tickets en pause : aucun.
- Backlog : voir les issues du dépôt.
- Prochaine tâche : la première issue `status/ready` (ou équivalent).

## Workflow

Voir AGENTS.md (section workflow). Résumé : issue → branche typée → checks
locaux → commit conventionnel via `git commit -F <fichier>` → push → PR →
CI verte → squash-merge → fermer l'issue → sync miroirs → maj HANDOFF.md.

## Mémoire longue durée (.vibe/)

`.vibe/memory/` est gitignoré (local-only, jamais pushé). Outils dans
`.vibe/tools/` : `memory_search.py`, `memory_index.py`, `memgraph.py`,
`log_session.py`, `memory_backup.py`. Voir `.vibe/README.md` et le plugin
`.vibe/plugins/auris-devkit/`.

## Sécurité

Aucun secret dans git, même chiffré. Hooks `.githooks/` actifs
(`git config core.hooksPath .githooks`). Voir la skill
`auris-devkit:security-baseline`.
"""


def main():
    if len(sys.argv) != 2:
        print(__doc__)
        return 1
    tgt = os.path.abspath(sys.argv[1])
    if not os.path.isdir(os.path.join(tgt, ".git")):
        print(f"ERREUR: {tgt} n'est pas un dépôt git", file=sys.stderr)
        return 1

    def cp_rel(src, dst):
        s = os.path.join(REPO, src)
        d = os.path.join(tgt, dst)
        if not os.path.isdir(s) and not os.path.isfile(s):
            print(f"  (ignoré, absent ici: {src})")
            return
        os.makedirs(os.path.dirname(d), exist_ok=True)
        if os.path.isdir(s):
            shutil.copytree(s, d, dirs_exist_ok=True)
        else:
            shutil.copy2(s, d)
        print(f"  copié: {src} -> {dst}")

    print(f"Bootstrap du devkit dans {tgt}")
    cp_rel(".vibe/plugins/auris-devkit", ".vibe/plugins/auris-devkit")
    cp_rel(".vibe/tools", ".vibe/tools")
    cp_rel(".githooks", ".githooks")

    subprocess.run(["git", "-C", tgt, "config", "core.hooksPath", ".githooks"], check=False)
    print("  git config core.hooksPath .githooks")

    agents = os.path.join(tgt, "AGENTS.md")
    if os.path.isfile(agents):
        with open(agents, encoding="utf-8") as f:
            cur = f.read()
        if "auris-devkit" not in cur:
            with open(agents, "a", encoding="utf-8", newline="") as f:
                f.write(AGENTS_SECTION)
            print("  section devkit ajoutée à AGENTS.md")
    else:
        with open(agents, "w", encoding="utf-8", newline="") as f:
            f.write("# AGENTS.md\n" + AGENTS_SECTION)
        print("  AGENTS.md créé")

    handoff = os.path.join(tgt, "HANDOFF.md")
    if not os.path.isfile(handoff):
        with open(handoff, "w", encoding="utf-8", newline="") as f:
            f.write(HANDOFF_SKELETON)
        print("  HANDOFF.md squelette créé")

    gi = os.path.join(tgt, ".gitignore")
    line = ".vibe/memory/"
    existing = ""
    if os.path.isfile(gi):
        with open(gi, encoding="utf-8") as f:
            existing = f.read()
    if line not in existing:
        with open(gi, "a", encoding="utf-8", newline="") as f:
            if existing and not existing.endswith("\n"):
                f.write("\n")
            f.write(line + "\n")
        print("  .vibe/memory/ ajouté au .gitignore")

    print("""
Étapes suivantes :
  1. Dans Vibe : trust le dossier du projet, puis /reload (ou nouvelle session).
  2. Le hook session_start injectera l'état de HANDOFF.md à chaque ouverture.
  3. `python3 .vibe/tools/memory_index.py` pour construire l'index mémoire initial.
  4. Première session : lire AGENTS.md + HANDOFF.md, remplir la section État.
""")
    return 0


if __name__ == "__main__":
    sys.exit(main())
