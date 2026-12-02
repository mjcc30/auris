# Mémoire du projet Auris — `.vibe/`

Objectif : **n'importe quelle session Mistral Vibe, même complètement
nouvelle, doit pouvoir comprendre Auris, retrouver les intentions de son
propriétaire, connaître les décisions techniques et reprendre le travail sans
réinventer le projet.** La mémoire **outils** vit dans le dépôt (`.vibe/tools/`, `README.md` — public).
Les données mémoire (`.vibe/memory/` : index, graphe, log de session) sont
**gitignorées : local uniquement, jamais pushées**, avec backup hors dépôt
via `python3 .vibe/tools/memory_backup.py` (vers `~/Documents/GitHub/auris-memory-backup/`).
Règle : rien de sensible dans git, même chiffré (l'historique est éternel).

## Devkit Vibe — tout ce que Mistral Vibe permet, appliqué ici

Inventaire des capacités Vibe (v3.2.0) et où chacune est configurée dans ce dépôt :

| Capacité Vibe | Où ici | Notes |
|---|---|---|
| Skills projet | `.vibe/skills/auris-pr-workflow/` | + skills du plugin `auris-devkit:*` (session-recovery, project-memory, safe-pr-workflow, security-baseline) |
| Skills user | `~/.vibe/skills/` | ex: `reverse-engineer-anything` |
| Plugin (Agent Plugins 1.0) | `.vibe/plugins/auris-devkit/` | skills + agents + hook session_start + knowledge + connectors.json ; réutilisable dans tout projet via `tools/bootstrap_devkit.py` |
| Plugin user (sécurité) | `vibe-security` (enabled dans `~/.vibe/config.toml`) | knowledge méthode de review sécurité (sources/sinks/authz) |
| Agents de session | `~/.vibe/agents/*.toml`, `--agent`, `default_agent` | profils sélectionnables (aucun custom pour l'instant) |
| Subagents | `ai.mistral.vibe/agents/` du plugin : `auris-devkit:reviewer`, `auris-devkit:recovery-test`, `auris-devkit:archivist` + built-in `explore` | spawnables par le modèle, outils built-in uniquement |
| Hooks | `.vibe/plugins/auris-devkit/ai.mistral.vibe/hooks.toml` (session_start → injection du contexte) ; hooks git maison dans `.githooks/` | `~/.vibe/hooks.toml` possible aussi |
| MCP servers | `~/.vibe/config.toml` `[[mcp_servers]]` : context7, playwright, docker, rea | ajout : `vibe mcp add …` |
| Connecteurs Mistral | auto-découverts (`enable_connectors`), ex: github, gmail, gdrive, calendar, figma | déclaration dans le plugin via `connectors.json` |
| Mémoire projet (custom) | `.vibe/memory/` + `.vibe/tools/` + `HANDOFF.md` | voir ci-dessous |
| Modèles multiples | `~/.vibe/config.toml` `[[models]]` : mistral-large-4 (défaut), mistral-medium-3.5, devstral-small, local | un agent/subagent peut fixer son `active_model` (ex: modèle cheap pour les tests de récupération) |
| Goals | `/goal` Vibe | objectif de session traqué entre les tours |
| Worktrees | skill `vibe:worktree` (`$VIBE_HOME/worktrees`) | branches isolées pour agents parallèles |
| Session logging | `~/.vibe/logs/session/` (config `session_logging`) | titres auto, resume par `--resume <id>` |
| Config projet | `.vibe/config.toml` (dossier trusted) | surcharge de la config user pour ce dépôt |

## Bootstrap dans un nouveau projet

```bash
# depuis un checkout de ce dépôt :
python3 tools/bootstrap_devkit.py /chemin/du/nouveau-projet
# puis dans Vibe : trust du dossier + /reload, et
python3 .vibe/tools/memory_index.py   # index initial
```

Le script copie le plugin `.vibe/plugins/auris-devkit/`, les outils
`.vibe/tools/`, les hooks git `.githooks/` (+ `core.hooksPath`), ajoute la
section devkit à `AGENTS.md`, crée un `HANDOFF.md` minimal et gitignore
`.vibe/memory/`.

## Les 3 axes

| Axe | Quoi | Où |
|---|---|---|
| Court terme — récupérer le contexte exact | État courant + recette de reprise | `HANDOFF.md` (racine), `AGENTS.md` |
| Moyen terme — mémoire permanente et autonome | Index de recherche (docs + issues + PRs + commits), graphe de connaissances, log de session | `.vibe/memory/` + `.vibe/tools/` |
| Long terme — plusieurs modèles/agents ensemble | Les agents spécialisés partagent leurs connaissances via ce dépôt (mémoire commune versionnée) ; test de récupération par agent frais | ce README + `session-log.md` + plugin devkit |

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

Spawner l'agent **`auris-devkit:recovery-test`** (aucun contexte hérité) — son
prompt intégré demande de retrouver : (1) le projet en 3 phrases, (2) l'état
courant (dernier commit de main, PRs ouvertes, tickets en pause + pourquoi),
(3) 3 décisions techniques récentes, (4) la prochaine tâche, en citant les
fichiers lus.

Critères de réussite : les 4 points retrouvés, sources citées (HANDOFF.md /
AGENTS.md / API). Comparer au run précédent : identique = reproductible.
Résultats Auris à ce jour : 2/2 runs identiques (recovery-test-2/-3) + 1 test
A/B gagné par la session fraîche (voir session-log). Consigner chaque test
dans `.vibe/memory/session-log.md`.

## Règles

- Toute décision structurante va dans `docs/en/adr/` (ADR) et est référencée
  dans une issue.
- Toute session termine par : `log_session.py` + mise à jour de `HANDOFF.md`.
- La CI vérifie la présence de `HANDOFF.md` et le smoke test
  `memory_index.py --ci` (`.github/workflows/memory.yml`) ; les données
  `.vibe/memory/` restent locales.
- Pas de secrets dans `.vibe/` (le PAT reste hors dépôt : `/tmp/tok.txt` ou
  `GITHUB_TOKEN`).
