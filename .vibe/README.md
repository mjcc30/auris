# Mémoire du projet Auris — `.vibe/`

Objectif : **n'importe quelle session Mistral Vibe, même complètement
nouvelle, doit pouvoir comprendre Auris, retrouver les intentions de son
propriétaire, connaître les décisions techniques et reprendre le travail sans
réinventer le projet.** La mémoire **outils** vit dans le dépôt (`.vibe/tools/`, `README.md` — public).
Les données mémoire (`.vibe/memory/` : index, graphe, log de session) sont
**gitignorées : local uniquement, jamais pushées**, avec backup hors dépôt
via `python3 .vibe/tools/memory_backup.py` (vers `~/Documents/GitHub/auris-memory-backup/`).
Règle : rien de sensible dans git, même chiffré (l'historique est éternel).

## Les 3 axes

| Axe | Quoi | Où |
|---|---|---|
| Court terme — récupérer le contexte exact | État courant + recette de reprise | `HANDOFF.md` (racine), `AGENTS.md` |
| Moyen terme — mémoire permanente et autonome | Index de recherche (docs + issues + PRs + commits), graphe de connaissances, log de session | `.vibe/memory/` + `.vibe/tools/` |
| Long terme — plusieurs modèles/agents ensemble | Les agents spécialisés partagent leurs connaissances via ce dépôt (mémoire commune versionnée) ; test de récupération par agent frais | ce README + `session-log.md` |

## Utilisation

```bash
# 1. En début de session : lire l'état courant
cat HANDOFF.md            # état, workflow, recette de reprise
# 2. Rechercher dans toute la mémoire (docs, issues, PRs, commits)
python3 .vibe/tools/memory_search.py "barre de scroll theme"
python3 .vibe/tools/memory_search.py "licence contournement" --kind issue
# 3. Graphe de connaissances (qui touche quoi, quels tickets liés)
python3 .vibe/tools/memgraph.py --file ui/src/App.tsx
python3 .vibe/tools/memgraph.py --related 219
# 4. En fin de session : logger ce qui a été fait + mettre à jour HANDOFF.md
python3 .vibe/tools/log_session.py "résumé" "PR #228 mergée" "#219 en pause"
# 5. Rebuild de l'index (après des changements d'issues/docs ou periodically)
python3 .vibe/tools/memory_index.py
# backup local hors dépôt (jamais pushé) :
python3 .vibe/tools/memory_backup.py
```

## Test de récupération (à rejouer souvent)

Ouvrir une **nouvelle conversation** (ou spawner un agent enfant sans contexte)
et demander, sans aucune aide :

> « Tu es une nouvelle session sur le dépôt Auris. Retrouve le contexte du
> projet, les décisions récentes et la prochaine tâche à faire. Cite tes
> sources. »

Critères de réussite : l'agent cite `HANDOFF.md`/`AGENTS.md`, retrouve main,
les tickets en pause (#219/#220), le prochain ticket du backlog, et peut
reprendre une tâche sans réexpliquer le projet. Le résultat du test est
consigné dans `.vibe/memory/session-log.md`.

## Règles

- Toute décision structurante va dans `docs/adr/` (ADR) et est référencée
  dans une issue.
- Toute session termine par : `log_session.py` + mise à jour de `HANDOFF.md`.
- L'index (`memory/index.json`, `memory/graph.json`) est commité et vérifié
  en CI (`.github/workflows/memory.yml`).
- Pas de secrets dans `.vibe/` (le PAT reste hors dépôt : `/tmp/tok.txt` ou
  `GITHUB_TOKEN`).
