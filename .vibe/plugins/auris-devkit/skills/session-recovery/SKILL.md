---
name: session-recovery
description: Load this skill when arriving in a project as a brand-new session (fresh context, compaction, crash, another machine) to recover full working context: read AGENTS.md + HANDOFF.md, check git state, open PRs and paused tickets, local branches, then resume the backlog. Also explains how to run the reproducible recovery test with the auris-devkit:recovery-test agent.
---

# Session recovery — reprendre un projet sans contexte

Tu es une session neuve sur ce dépôt. Objectif : être opérationnel sans
réexpliquer le projet. Suis cette recette dans l'ordre.

## 1. État git

```bash
git fetch origin
git checkout main && git reset --hard origin/main   # si aucun travail local à perdre
git status                                           # doit être clean
git branch                                           # branches locales en cours (notées dans HANDOFF.md)
git log --oneline -15
```

## 2. Contexte projet (dans cet ordre)

1. `AGENTS.md` (racine) — conventions, commandes, gotchas.
2. `HANDOFF.md` (racine) — état courant : dernier commit de main, PRs
   ouvertes, tickets en pause + pourquoi, backlog, prochaine tâche, branches
   locales non pushées. **C'est le fichier le plus important.**
3. `docs/en/adr/` — décisions structurantes.
4. Si `.vibe/tools/` existe : `python3 .vibe/tools/memory_search.py "<sujet>"`
   (index docs + issues + PRs + commits), `python3 .vibe/tools/memgraph.py --file <path>`.

## 3. État distant (si un remote GitHub existe et un token est dispo)

Lister les PRs ouvertes et les issues en pause/bloquées (API, labels
`status/blocked`…). Ne jamais utiliser de token trouvé dans le dépôt —
seulement une variable d'environnement ou un fichier hors dépôt.

## 4. Reprendre le travail

Suivre la prochaine tâche indiquée dans HANDOFF.md / le backlog. Ne jamais
repartir de zéro si HANDOFF.md existe.

## 5. Tester la récupération (reproductibilité)

Spawner l'agent `auris-devkit:recovery-test` (aucun contexte hérité) : il doit
retrouver seul (1) le projet en 3 phrases, (2) l'état courant, (3) 3 décisions
techniques, (4) la prochaine tâche, en citant ses sources. Comparer sa réponse
au run précédent (consigné dans `.vibe/memory/session-log.md`) : identique =
la mémoire du dépôt suffit.

## Règle de fin de session

Avant de terminer : `python3 .vibe/tools/log_session.py "<résumé>" "<puces>"`,
mettre à jour la section « ## État » de HANDOFF.md, rebuild de l'index
(`memory_index.py`), backup (`memory_backup.py`). Ou spawner
`auris-devkit:archivist`.
