---
name: project-memory
description: Load this skill to use or maintain the project's long-term memory system (.vibe/memory + .vibe/tools): build/search the TF-IDF index over docs+issues+PRs+commits, the knowledge graph, session logging, and out-of-repo backups. Data is gitignored and never pushed; no secrets ever enter the memory.
---

# Mémoire projet — `.vibe/memory/` + `.vibe/tools/`

## Principes

- `.vibe/memory/` (index.json, graph.json, session-log.md) est **gitignoré :
  local-only, jamais pushé**. Backup hors dépôt via `memory_backup.py`.
- `.vibe/tools/` (les scripts) est versionné — c'est la partie publique.
- **Aucun secret dans la mémoire** (même chiffré), les backups inclus.

## Commandes

```bash
# Recherche sémantique dans docs + issues + PRs + commits
python3 .vibe/tools/memory_search.py "<requête en français ou anglais>"
python3 .vibe/tools/memory_search.py "<requête>" --kind issue     # issues/PRs seuls
python3 .vibe/tools/memory_search.py "<requête>" --json

# Graphe de connaissances
python3 .vibe/tools/memgraph.py --file <chemin/fichier>
python3 .vibe/tools/memgraph.py --related <numéro issue/PR>
python3 .vibe/tools/memgraph.py --node <id>

# Rebuild de l'index (après changements de docs/issues, ou périodiquement)
python3 .vibe/tools/memory_index.py            # build
python3 .vibe/tools/memory_index.py --ci       # validation (CI smoke test)

# Log de session (à chaque fin de session)
python3 .vibe/tools/log_session.py "<résumé>" "<puce>" "<puce>"

# Backup hors dépôt / restore
python3 .vibe/tools/memory_backup.py                 # -> dossier daté hors repo
python3 .vibe/tools/memory_backup.py --list
python3 .vibe/tools/memory_backup.py --restore <dir>
```

## Quand quoi

- Début de session : lire HANDOFF.md, puis `memory_search.py` sur le sujet du jour.
- Fin de session : `log_session.py`, mise à jour de HANDOFF.md, `memory_index.py`,
  `memory_backup.py`.
- Test de récupération périodique : voir la skill `auris-devkit:session-recovery`.
