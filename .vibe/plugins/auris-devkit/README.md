# Auris Devkit — plugin Vibe réutilisable

Ce plugin empaquette tout le toolkit « anti-amnésie + sécurité + workflow » développé
sur le projet Auris, au format natif **Agent Plugins 1.0**, pour pouvoir l'installer
en l'état dans n'importe quel autre projet Vibe.

## Contenu

| Composant | Chemin | Rôle |
|---|---|---|
| Skills | `skills/*/SKILL.md` | `auris-devkit:session-recovery`, `auris-devkit:project-memory`, `auris-devkit:safe-pr-workflow`, `auris-devkit:security-baseline` |
| Subagents | `ai.mistral.vibe/agents/*.toml` | `auris-devkit:reviewer`, `auris-devkit:recovery-test`, `auris-devkit:archivist` (spawnables par le modèle) |
| Hook | `ai.mistral.vibe/hooks.toml` | `session_start` : injecte l'état du projet (HANDOFF.md + tail du session-log) dans le contexte de chaque nouvelle session |
| Knowledge | `ai.mistral.vibe/knowledge/*/KNOWLEDGE.md` | méthode mémoire projet, baseline sécurité |
| Connecteurs | `connectors.json` | déclaration du connecteur github (outils utiles) |
| Script hook | `scripts/session_context.py` | helper du hook session_start (léger, fail-open) |

## Installer dans un nouveau projet

Depuis un checkout du dépôt Auris :

```bash
python3 tools/bootstrap_devkit.py /chemin/du/nouveau-projet
```

Le script copie le plugin vers `<projet>/.vibe/plugins/auris-devkit/`, les outils
mémoire vers `<projet>/.vibe/tools/`, les hooks git vers `<projet>/.githooks/`
(+ `git config core.hooksPath .githooks`), ajoute la section devkit à `AGENTS.md`,
crée un `HANDOFF.md` minimal si absent, et ajoute `.vibe/memory/` au `.gitignore`.

Ou à la main :

```bash
mkdir -p <projet>/.vibe/plugins
cp -r .vibe/plugins/auris-devkit <projet>/.vibe/plugins/
cp -r .vibe/tools <projet>/.vibe/tools/
cp -r .githooks <projet>/.githooks/
git -C <projet> config core.hooksPath .githooks
echo ".vibe/memory/" >> <projet>/.gitignore
```

Puis, dans Vibe : **trust** le dossier du projet, puis `/reload` (ou nouvelle session).
Le hook `session_start` injecte alors automatiquement l'état lu dans `HANDOFF.md`
(s'il existe) à l'ouverture de chaque session.

## Conventions attendues dans le projet cible

- `HANDOFF.md` à la racine : état courant, workflow, recette de reprise (lu en
  premier / mis à jour en dernier à chaque session).
- `AGENTS.md` à la racine : conventions du projet (découverte automatique par Vibe).
- `.vibe/tools/` : scripts mémoire (`memory_index.py`, `memory_search.py`,
  `memgraph.py`, `log_session.py`, `memory_backup.py`).
- `.vibe/memory/` : données mémoire, **gitignorées, jamais pushées**, backup hors dépôt.
- `.githooks/` : pre-commit/pre-push anti-fuite de secrets + commit-msg conventionnel.

## Règles de sécurité absolues

Aucun secret dans git, même chiffré (l'historique est éternel). Les secrets vivent
hors du dépôt : variables d'environnement, `~/.vibe/.env` (jamais lu par l'agent),
GitHub Secrets, gestionnaire externe (SOPS + KMS…). Voir la skill
`auris-devkit:security-baseline` et la knowledge `auris-devkit:security-baseline`.
